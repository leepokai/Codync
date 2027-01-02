//! What an agent does between the host's prompts: what it reports running apart from its turn ([`Event::Task`]: a
//! command, a workflow or a subagent it started in the background, a monitor), and the turns it begins by itself once
//! such work ends. In a bot's own chat such a turn is a turn of the chat's, whose last message is the reply, and the
//! work keeps the agent running. In a thread its task waits on that work between turns, the list shows in the thread,
//! and the turn the agent then begins is a turn of the thread's, whose last message is the task's report when nothing
//! else still runs. A side's fork on a page is a thread in this: its question waits on that work, and its agent's own turn
//! is one of its round's (`chat::rounds`), or is stopped once that round is over.

use super::cmd::HostTurn;
use super::{Actor, Done, inflight};
use crate::analytics::{self, Event as Analytics};
use crate::chat::rounds;
use crate::chat::team::{Hold, conversation};
use crate::chat::work::{self, SettleWhy};
use crate::hub::{BackgroundKind, BackgroundTask, BotStatus};
use crate::store::Lane;
use codync_agent::acp::{RpcError, StopReason};
use codync_agent::events::{Task, TaskChange, TaskEnd, TaskKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long after its background work ended an agent has to begin its own turn about it before the host asks a thread
/// for its report (`work::settle`), and a chat is free for its rebase; `CODYNC_OWN_TURN_WAIT_SECS` sets it for the
/// end-to-end test.
pub(super) fn own_turn_wait() -> Duration {
    static SET: std::sync::LazyLock<Duration> = std::sync::LazyLock::new(|| {
        std::env::var("CODYNC_OWN_TURN_WAIT_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .map_or(Duration::from_mins(1), Duration::from_secs)
    });
    *SET
}

/// How long after a turn towards a goal an agent has to begin the next for both to be one turn of the chat's: it begins
/// one after another, with no more between them than it takes to save the last.
const OWN_TURN_REST: Duration = Duration::from_secs(1);

/// The end of the agent's own turn, held until the agent began no other ([`OWN_TURN_REST`]).
pub(super) struct Rest {
    until: Instant,
    /// From when a message that waits goes first.
    yields: Instant,
    end: Done,
}

impl Rest {
    pub(super) fn new(wait: Duration, end: Done) -> Self {
        let now = Instant::now();
        Self { until: now + wait, yields: now, end }
    }

    /// One a message that waits ends only after `quiet`: the agent didn't say that its turn is over.
    pub(super) fn yielding_after(self, quiet: Duration) -> Self {
        Self { yields: self.yields + quiet, ..self }
    }

    fn over(&self, message_waits: bool) -> bool {
        let now = Instant::now();
        now >= self.until || (message_waits && now >= self.yields)
    }
}

/// A prompt's answer to a turn that nothing failed in, for one of the agent's own, which no prompt answers.
pub(super) fn finished() -> Value {
    json!({"stopReason": "end_turn"})
}

/// A turn the agent began by itself.
pub(super) enum AgentTurn {
    /// No turn of the thread ran: it is one, and its end ends it.
    Own(OwnTurn),
    /// A turn of the thread ran: that turn goes on with it, and ends once both have (`turn_ended`).
    Joined(OwnTurn),
}

impl AgentTurn {
    fn is(&self, turn: &OwnTurn) -> bool {
        let this = self.turn();
        (&this.id, &this.session) == (&turn.id, &turn.session)
    }

    fn turn(&self) -> &OwnTurn {
        let (Self::Own(this) | Self::Joined(this)) = self;
        this
    }

    /// The agent began `next` as this one had ended: the chat's turn goes on with it.
    fn go_on(&mut self, next: OwnTurn) {
        let (Self::Own(this) | Self::Joined(this)) = self;
        *this = next;
    }
}

/// Which turn it is: the adapter's id for it, which each session of the agent's counts for itself, and its session.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct OwnTurn {
    id: String,
    session: Option<String>,
    /// The agent goes on towards a goal, so it may begin the next as this one ends.
    towards_goal: bool,
}

impl OwnTurn {
    pub(super) fn of(id: &str, session: Option<&str>) -> Self {
        Self { id: id.to_owned(), session: session.map(str::to_owned), towards_goal: false }
    }

    pub(super) fn goal(id: &str, session: Option<&str>) -> Self {
        Self { towards_goal: true, ..Self::of(id, session) }
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// Whether it goes on towards a goal of `session`'s.
    pub(super) fn is_round_in(&self, session: &str) -> bool {
        self.towards_goal && self.session() == Some(session)
    }
}

/// How far the chat's running turn is over before its end is handled (`on_turn_done`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ending {
    /// It runs, or ends with its prompt's answer.
    No,
    /// The turn the agent began by itself ended it, and that end is on its way.
    Sent,
    /// The agent began another by itself behind it: what it says next is read once this one has ended.
    NextWaits,
}

/// What became of a turn the agent began by itself.
pub(super) enum Begun {
    /// It is the chat's turn, or goes on in the one that runs.
    Shown,
    /// No chat shows it, and it runs on.
    Unshown,
    /// Nothing new: it ran already, or can't any more.
    Nothing,
}

impl Actor {
    /// A report about the agent's background work, from session `session`.
    pub(super) async fn on_task(&mut self, task: Task, session: Option<&str>) {
        if self.conn.as_ref().is_some_and(|c| c.adapter() == codync_agent::acp::Adapter::Claude) {
            let branch = match &task.change {
                TaskChange::Started { kind: TaskKind::Workflow, tool_call, .. } => {
                    let entry = tool_call.as_ref().and_then(|id| self.tools.get(id)).map(String::as_str);
                    crate::workflows::native::branch(&self.hub.store, &self.cfg, entry).await
                }
                _ => None,
            };
            crate::workflows::native::record(&self.hub, &self.cfg.id, &task.id, &task.change, branch.as_deref());
        }
        let failure = task.failure();
        let Task { id, change, .. } = task;
        match change {
            TaskChange::Started { kind: TaskKind::Turn, .. } => self.agent_turn_began(OwnTurn::of(&id, session)).await,
            TaskChange::Started { kind: TaskKind::Goal, .. } => {
                self.agent_turn_began(OwnTurn::goal(&id, session)).await;
            }
            TaskChange::Started { kind, name, description, .. } => {
                let kind = kind_of(kind);
                let activity = description.filter(|d| *d != name);
                let task = BackgroundTask { id, kind, name, activity, started_at: crate::store::now_ms() };
                self.capture(kind, "started");
                self.hub.set_runtime(&self.cfg.id, |r| r.background.push(task));
            }
            TaskChange::Workflow { activity: Some(activity), .. }
            | TaskChange::Progress { activity: Some(activity) } => self.hub.set_runtime(&self.cfg.id, |r| {
                if let Some(task) = r.background.iter_mut().find(|t| t.id == id) {
                    task.activity = Some(activity);
                }
            }),
            TaskChange::Ended(end) if self.agent_turn.as_ref().is_some_and(|t| t.is(&OwnTurn::of(&id, session))) => {
                self.agent_turn_ended(end, failure);
            }
            TaskChange::Ended(end) => self.background_ended(&id, end).await,
            _ => {}
        }
    }

    /// Whether the agent still runs something it reported, or a turn it began by itself.
    pub(super) fn runs_in_background(&self) -> bool {
        self.agent_turn.is_some() || !self.hub.runtime(&self.cfg.id).background.is_empty()
    }

    /// The agent is to begin a turn by itself from now on, within [`own_turn_wait`].
    pub(super) fn expect_own_turn(&mut self) {
        self.own_turn_due = Some(Instant::now() + own_turn_wait());
    }

    /// Whether the agent is about to begin a turn by itself, about work that just ended.
    pub(super) fn owes_own_turn(&self) -> bool {
        self.own_turn_due.is_some_and(|due| Instant::now() < due)
    }

    /// Whether what the agent runs is answered in this very conversation, so no fresh one is offered meanwhile. In a
    /// bot's own chat a command alone isn't: it may be a server, meant to stay.
    pub(super) fn answers_later(&self) -> bool {
        let serving = if self.cfg.is_thread() { 0 } else { usize::MAX };
        self.owes_own_turn() || awaited(&self.hub.runtime(&self.cfg.id).background, serving)
    }

    /// Whether the thread's task waits on what the agent still runs: a turn it began by itself, or reported work
    /// ([`waits_on_background`](Self::waits_on_background)).
    pub(super) async fn awaits_background(&self) -> bool {
        self.agent_turn.is_some() || self.waits_on_background().await
    }

    /// Whether the thread's task waits on what the agent reports running ([`awaited`]), beside the commands that left
    /// a server listening, read now: a server starts and stops while its command runs, so no count stays true.
    pub(super) async fn waits_on_background(&self) -> bool {
        let background = self.hub.runtime(&self.cfg.id).background;
        // Nothing, or something besides commands, settles it without reading what listens.
        if background.is_empty() || awaited(&background, usize::MAX) {
            return !background.is_empty();
        }
        awaited(&background, self.hub.dev_servers.agent_serving_commands(&self.cfg.id).await)
    }

    /// A thread's turn ends: while its agent still runs something, or is about to begin a turn about what that said,
    /// what held this turn holds that one too ([`inflight::background_hold`]).
    pub(super) fn keep_background_hold(&self) {
        if !self.cfg.is_thread() {
            return;
        }
        let (store, id) = (&self.hub.store, &self.cfg.id);
        let hold = if self.runs_in_background() || self.own_turn_due.is_some() {
            inflight::background_hold(store, id).joined(self.hub.ceilings.held(id))
        } else {
            Hold::FREE
        };
        if let Err(error) = inflight::keep_background_hold(store, id, hold) {
            tracing::warn!(bot = %id, error = format!("{error:#}"), "couldn't keep what holds background work");
        }
    }

    async fn background_ended(&mut self, id: &str, end: TaskEnd) {
        let mut ended = None;
        self.hub.set_runtime(&self.cfg.id, |r| {
            if let Some(at) = r.background.iter().position(|t| t.id == id) {
                ended = Some(r.background.remove(at));
            }
        });
        // An end the adapter reports twice (with its output file the second time) is one.
        let Some(task) = ended else { return };
        self.capture(task.kind, end.as_str());
        if end == TaskEnd::Lost
            && let Some(in_place) = &mut self.in_place
        {
            in_place.lost(1);
        }
        self.idle_from_now();
        // The agent hears nothing of a stop, or of work it lost track of, so no turn of its own follows. Otherwise it
        // begins one by itself about what the work said, within `own_turn_wait`.
        let answered = matches!(end, TaskEnd::Completed | TaskEnd::Failed);
        if !self.cfg.is_thread() {
            // Its own chat may be free for the rebase then. A turn that runs answers what ended in it, unless it is a
            // compaction, which that turn follows.
            if answered && (self.turn.is_none() || self.compacting.is_some()) {
                self.expect_own_turn();
            } else if self.turn.is_none() {
                self.check_rebase(analytics::RebaseCause::BackgroundEnd).await;
            }
            return;
        }
        if self.turn.is_some() || self.awaits_background().await {
            return;
        }
        // The thread's report: the end of the turn the agent begins, else asked for, now where none follows or once it
        // began none (`tend_own_turn`).
        if !answered && !self.held() {
            work::settle(&self.hub, &self.cfg, SettleWhy::BackgroundStopped);
        } else {
            self.expect_own_turn();
        }
    }

    /// On the actor's tick, between turns: the agent never began its own turn after its background work ended, so none
    /// follows. The bot's own chat is free for its rebase; a thread is asked for its report (`work::settle`), once it
    /// waits on no one. While it still seems to (a server's command read as a command it waits on, when what listens
    /// couldn't be read), the wait starts again rather than leaving the task working with no one left to settle it.
    pub(super) async fn tend_own_turn(&mut self) {
        self.tend_stop().await;
        // Before the rest, whose end leaves no turn to tell the silence by.
        self.tend_untold().await;
        // A message that waits goes next, whatever the agent would go on with.
        if self.own_turn_rest.as_ref().is_some_and(|rest| rest.over(!self.queue.is_empty())) {
            self.end_rested_turn();
            // One that tells of no round may be in the next: what it says there is part of the message's turn.
            if self.ending == Ending::Sent && self.goes_on_untold() {
                self.ending = Ending::NextWaits;
            }
        }
        if self.turn.is_some() || self.in_place.is_some() || self.own_turn_due.is_none() || self.owes_own_turn() {
            return;
        }
        if !self.cfg.is_thread() {
            self.own_turn_due = None;
            self.check_rebase(analytics::RebaseCause::BackgroundEnd).await;
        } else if self.held() {
            // Asked once what it waits for came.
        } else if self.awaits_background().await {
            self.expect_own_turn();
        } else {
            self.own_turn_due = None;
            work::settle(&self.hub, &self.cfg, SettleWhy::BackgroundEnded);
        }
    }

    /// The agent's next message says that it began a turn by itself in `session`, once it had answered the prompt
    /// `answered`. Behind the chat's turn, whose end is still on its way here, it is no part of that one: it waits for
    /// that end, and so for a message that waits, whose turn it then joins. One the user's Stop holds for is stopped in
    /// the turn it ended (`after_stop`), a thread's task goes on with its agent, and one in another session (a workflow
    /// step's) shows nowhere, so nothing waits for it.
    pub(super) fn own_turn_comes(&mut self, session: Option<&str>, kind: TaskKind, answered: Option<i64>) {
        let prompt_over = self.agent_turn.is_none() && answered.is_some() && answered == self.prompt_id;
        let over = prompt_over || self.ending == Ending::Sent;
        let in_chat =
            session == self.session_id.as_deref() && session.is_some_and(|session| self.turn_in(session).is_some());
        let stopped = kind == TaskKind::Goal && self.turns_held_stop().is_some();
        if over && in_chat && !stopped && !self.cfg.is_thread() {
            self.ending = Ending::NextWaits;
            // A rebase, which would stop the agent, waits for it too.
            self.expect_own_turn();
        }
    }

    /// The agent began a turn by itself (to answer what its background work said as it ended, or to go on towards a
    /// goal): while no turn of the thread runs, it is one, so what it does shows and asks as a turn's does, and its end
    /// ends it as one.
    pub(super) async fn own_turn_begins(&mut self, own: OwnTurn) -> Begun {
        let Some(conn) = &self.conn else { return Begun::Nothing };
        let session = own.session.clone();
        let session = session.as_deref();
        // Told before its session closed, which ended it (`stop_unanswered`).
        if conn.sessions.stop_own_turn_by_closing() && session.is_some_and(|session| !self.holds(session)) {
            return Begun::Nothing;
        }
        // Told again while it runs, it is in its next round.
        if self.own_turn_rest.is_none() && self.agent_turn.as_ref().is_some_and(|turn| turn.is(&own)) {
            self.part_text();
            return Begun::Nothing;
        }
        // A bot's process also runs its routines' and groups' sessions: only its chat's own turns are the chat's.
        let in_chat = !self.cfg.is_thread();
        if in_chat && (session.is_none() || session != self.session_id.as_deref()) {
            self.own_turn_unshown("other_session");
            return Begun::Unshown;
        }
        if in_chat && self.turn.is_some() && session != self.turn_session.as_deref() {
            self.own_turn_unshown("busy");
            return Begun::Unshown;
        }
        // A side on a page has a session for each round. That of one that is over stays open only while a server it left
        // runs: what it read holds nothing that runs by now, so it takes no part in that.
        let page = conversation::of_fork(&self.hub.store, &self.cfg.id).map(|(page, _)| page.to_owned());
        if page.is_some() && session.is_some_and(|session| self.session_id.as_deref() != Some(session)) {
            self.stop_own_turn(session).await;
            return Begun::Nothing;
        }
        self.own_turn_ends_in_place();
        self.own_turn_due = None;
        if self.turn.is_some() {
            self.count_passed_message();
            self.part_text();
            self.own_turn_rest = None;
            match &mut self.agent_turn {
                // The one before is over, though its end may come later: Codex's adapter first ends what a stopped one ran.
                Some(turn) => turn.go_on(own),
                None => self.agent_turn = Some(AgentTurn::Joined(own)),
            }
            return Begun::Shown;
        }
        if let Some(page) = page {
            // It is a turn of the round, for what it left running there.
            let Some(turn) = rounds::own_turn(&self.hub, &page, self.side()) else {
                self.stop_own_turn(session).await;
                return Begun::Nothing;
            };
            self.lane = turn.lane.clone();
            self.hub.team.start_turn(&self.cfg.id, turn.asked.hops);
            self.active_group = Some(turn);
        } else {
            self.turn_hops = self.hub.team.start_own_turn(&self.cfg.id);
        }
        // It goes on with what the turns before it read and left running, so it is held as they were, and to the rules
        // as they are now.
        let left = inflight::background_hold(&self.hub.store, &self.cfg.id);
        self.turn_carried = Some(left.joined(self.hub.ceilings.held(&self.cfg.id)));
        self.hold_turn();
        self.own_turn_unsynced = self.hub.ceilings.holds(&self.cfg.id) || !self.mode_is_set(session);
        self.side_turn_began("self");
        if in_chat {
            self.lane = Lane::main(&self.cfg.id);
            self.host_turn = Some(HostTurn::Own);
        }
        let turn = self.hub.store.max_turn(&self.lane.chat) + 1;
        self.turn = Some(turn);
        self.network.turn_began();
        let towards_goal = own.towards_goal;
        self.agent_turn = Some(AgentTurn::Own(own));
        work::thread_turn_starts(&self.hub, &self.cfg, &[]);
        // A thread whose task is over isn't taken up after a restart, and what it still says is no one's to go on with.
        self.set_inflight(self.resumes() && (in_chat || self.task_works()));
        if let Some(session) = session {
            self.turn_session = Some(session.to_owned());
        }
        self.turn_text = None;
        self.turn_entries.clear();
        self.turn_call = None;
        self.reset_turn_state();
        self.turn_turbo = self.conn.as_ref().is_some_and(|c| c.turbo);
        self.relay_own_turn(towards_goal);
        let (lane, session) = (self.lane.clone(), self.turn_session.clone());
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.status = BotStatus::Working;
            r.activity = "Thinking…".into();
            r.started_at = Some(crate::store::now_ms());
            r.lane = Some(lane);
            r.message = None;
            r.session = session;
        });
        // A turn of the agent's own after its task ended: the task took a progress line as its report (the bug this
        // property tracks), and how it ended (`endedBy`) says which way it was let go.
        let ended_by = self
            .cfg
            .thread_of
            .as_deref()
            .filter(|bot| !work::thread_works(&self.hub.store, bot, &self.cfg.id))
            .map(|bot| work::thread_ended_by(&self.hub.store, bot, &self.cfg.id).unwrap_or_default());
        let chat = if in_chat { "bot" } else { "thread" };
        let properties =
            json!({"agent": self.cfg.backend, "chat": chat, "afterEnd": ended_by.is_some(), "endedBy": ended_by});
        analytics::capture(&self.hub, Analytics::ThreadAgentTurn, properties.as_object().cloned().unwrap_or_default());
        Begun::Shown
    }

    /// The agent begins a turn by itself in the running one. A message sent between two of them may wait for one more,
    /// never for a second.
    pub(super) fn count_passed_message(&mut self) {
        if !self.message_waits() || self.turns_held_stop().is_some() {
            return;
        }
        self.passed_message += 1;
        if self.passed_message == 2 {
            tracing::warn!(bot = %self.cfg.id, "a message waits while the agent goes on by itself");
            let properties = json!({"agent": self.cfg.backend, "chat": self.cfg.chat_kind()});
            let properties = properties.as_object().cloned().unwrap_or_default();
            analytics::capture(&self.hub, Analytics::OwnTurnBeforeMessage, properties);
        }
    }

    /// The agent began a turn by itself in `session` for a round that is over: nobody waits for its words, so it ends.
    async fn stop_own_turn(&self, session: Option<&str>) {
        self.own_turn_unshown("earlier_round");
        let Some((conn, session)) = self.conn.as_ref().zip(session) else { return };
        if let Err(error) = conn.acp.session(session).cancel().await {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't stop a turn of a round that is over");
        }
    }

    /// A turn the agent began by itself that the chat doesn't show: nothing of it reaches the user.
    fn own_turn_unshown(&self, why: &str) {
        tracing::warn!(bot = %self.cfg.id, why, "a turn the agent began by itself isn't shown");
        let properties = json!({"agent": self.cfg.backend, "why": why});
        analytics::capture(&self.hub, Analytics::OwnTurnUnshown, properties.as_object().cloned().unwrap_or_default());
    }

    /// The turn the agent began by itself ended: the thread's turn ends as a prompt's does (`turn_ended`), with how
    /// the prompt it joined ended, if it did. A stop the user asked for still reads as one there (`stop_requested`).
    fn agent_turn_ended(&mut self, end: TaskEnd, failure: Option<RpcError>) {
        let ended = match end {
            TaskEnd::Completed | TaskEnd::Stopped => Ok(finished()),
            TaskEnd::Failed | TaskEnd::Lost => Err(failure.map_or_else(
                || {
                    // Nothing to tell the chain by: it can't move on.
                    if !self.base.fallbacks.is_empty() {
                        analytics::fallback_missed(&self.hub, &self.cfg.backend, analytics::Missed::OwnTurnNoReason);
                    }
                    anyhow::anyhow!("its agent's turn failed")
                },
                anyhow::Error::from,
            )),
        };
        // One that joined a prompt which still runs is over: the prompt goes on.
        let goes_on = self.own_turn_alone().is_some_and(|turn| turn.towards_goal);
        if end == TaskEnd::Completed && goes_on && !self.stop_requested && self.queue.is_empty() {
            self.own_turn_rest = Some(Rest::new(OWN_TURN_REST, ended));
        } else {
            self.end_agent_turn(ended);
        }
    }

    /// The turn the agent began by itself, when it alone holds the chat's turn: not one that joined a prompt which still
    /// runs.
    pub(super) fn own_turn_alone(&self) -> Option<&OwnTurn> {
        let alone = |turn: &&AgentTurn| matches!(turn, AgentTurn::Own(_)) || self.held_done.is_some();
        self.agent_turn.as_ref().filter(alone).map(AgentTurn::turn)
    }

    /// That turn, when the next host can take it over: the agent tells how it ends, and a prompt it joined ended as any
    /// does, since how it did isn't handed over. One of a conversation's side isn't: its round goes on with it.
    pub(super) fn own_turn_to_leave(&self) -> Option<&OwnTurn> {
        let told = self.own_turn_rest.is_none() && !self.own_turns_untold();
        let as_any = |prompt: &Done| prompt.as_ref().is_ok_and(|end| StopReason::of(end) == StopReason::EndTurn);
        let prompt_ended = self.joined_failure.is_none() && self.held_done.as_ref().is_none_or(as_any);
        let goes_on = told && prompt_ended && self.active_group.is_none();
        self.own_turn_alone().filter(|turn| goes_on && turn.session == self.turn_session)
    }

    /// Ends the chat's turn now where the agent's own already has, whether or not it would begin another.
    pub(super) fn end_rested_turn(&mut self) {
        if let Some(rest) = self.own_turn_rest.take() {
            self.end_agent_turn(rest.end);
        }
    }

    /// No prompt answers a turn the agent began by itself, so it ends here, with `own`: one it began with no turn of
    /// the thread's running; one it joined ends as the prompt did, once that has (still none while the prompt runs),
    /// failed when it failed (`joined_failure`).
    pub(super) fn end_agent_turn(&mut self, own: Done) {
        self.own_turn_rest = None;
        let done = match self.agent_turn.take() {
            Some(AgentTurn::Own(_)) => Some(own),
            Some(AgentTurn::Joined(_)) => {
                self.part_text();
                if let Err(error) = own {
                    self.joined_failure.get_or_insert(error);
                }
                self.held_done.take()
            }
            None => None,
        };
        if let (Some(done), Some(done_tx)) = (done, &self.done_tx) {
            self.ending = Ending::Sent;
            let _ = done_tx.send(done);
        }
    }

    /// The agent stopped (or crashed): the work it ran in the background is gone with it, and so is a turn it began
    /// by itself, or a compaction in place. Between turns, the thread's task that waited on that work fails.
    pub(super) fn background_lost(&mut self) {
        self.goal_disarmed(None);
        self.end_rested_turn();
        self.end_agent_turn(Err(anyhow::anyhow!("its agent stopped")));
        let lost = self.hub.runtime(&self.cfg.id).background;
        crate::workflows::native::finish(&self.hub, &self.cfg.id, &lost, TaskEnd::Lost);
        for task in &lost {
            self.capture(task.kind, TaskEnd::Lost.as_str());
        }
        if let Some(in_place) = &mut self.in_place {
            in_place.lost(lost.len());
        }
        self.end_in_place();
        if lost.is_empty() {
            return;
        }
        self.hub.set_runtime(&self.cfg.id, |r| r.background.clear());
        if self.turn.is_none() && self.cfg.is_thread() {
            let why = "its agent stopped while its background work still ran".to_owned();
            self.turn_over(work::Outcome::Failed(work::Failure::Agent, why));
        }
    }

    /// The agent's own turn on a held side session: its live session takes the hold now, as a queued turn's does before
    /// it starts, since the mode it was left in may approve tools by itself. A Turbo process can't be lowered: it is
    /// retired, which ends the turn; a session that doesn't switch in time is stopped. Unheld, one still in the mode
    /// from before the user's last pick switches as a running turn does ([`Self::mode_changed`]).
    pub(super) async fn hold_own_turn(&mut self) {
        if !std::mem::take(&mut self.own_turn_unsynced) || !matches!(self.agent_turn, Some(AgentTurn::Own(_))) {
            return;
        }
        if !self.hub.ceilings.holds(&self.cfg.id) {
            // The user picked another mode while the session was at rest: no turn of the bot's has switched it yet.
            return self.mode_changed().await;
        }
        self.enforce_turn_turbo_boundary().await;
        let Some(sid) = self.turn_session.clone().filter(|_| self.conn.is_some()) else { return };
        let switched = tokio::time::timeout(super::modes::MID_TURN_SWITCH, self.sync_mode(&sid)).await;
        let switched = switched.unwrap_or_else(|_| Err(anyhow::anyhow!("no answer in time")));
        if let Err(error) = switched {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "stopping an own turn that couldn't be held");
            analytics::approvals_sync_failed(&self.hub, analytics::ApprovalsStage::OwnTurn);
            if let Some(conn) = &self.conn {
                let _ = conn.acp.session(&sid).cancel().await;
            }
        }
    }

    pub(super) fn capture(&self, kind: BackgroundKind, outcome: &str) {
        let chat = self.cfg.chat_kind();
        let properties = json!({"agent": self.cfg.backend, "chat": chat, "kind": kind, "outcome": outcome});
        analytics::capture(&self.hub, Analytics::ThreadBackground, properties.as_object().cloned().unwrap_or_default());
    }
}

/// Whether reported work holds a thread's task: anything but a command, or more commands than `serving`, those of its
/// agent's commands that left a server listening. A server left listening is meant to stay, as one left detached is
/// ([`left_detached`](super::background_work)); any command beyond those is still at work (a build, a test run beside
/// a dev server).
fn awaited(background: &[BackgroundTask], serving: usize) -> bool {
    background.iter().any(|t| t.kind != BackgroundKind::Shell)
        || background.iter().filter(|t| t.kind == BackgroundKind::Shell).count() > serving
}

/// How a prompt that a turn of the agent's own joined ended: failed when either did.
pub(super) fn joined_end(prompt: Done, joined_failure: Option<anyhow::Error>) -> Done {
    match (prompt, joined_failure) {
        (Ok(_), Some(error)) => Err(error),
        (prompt, _) => prompt,
    }
}

fn kind_of(kind: TaskKind) -> BackgroundKind {
    match kind {
        TaskKind::Shell => BackgroundKind::Shell,
        TaskKind::Workflow => BackgroundKind::Workflow,
        TaskKind::Monitor => BackgroundKind::Monitor,
        _ => BackgroundKind::Other,
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::super::Cmd;
    #[cfg(unix)]
    use super::super::queue::turbo_tests::{finish, hears, wait_for_calls, writes};
    #[cfg(unix)]
    use super::super::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
    use super::*;
    #[cfg(unix)]
    use crate::store::EntryKind;
    #[cfg(unix)]
    use codync_agent::acp::Incoming;

    fn shell(id: &str) -> BackgroundTask {
        BackgroundTask { id: id.into(), kind: BackgroundKind::Shell, name: id.into(), activity: None, started_at: 0 }
    }

    #[test]
    fn a_command_beside_a_listening_server_still_holds_the_task() {
        assert!(awaited(&[shell("npm run dev"), shell("npm test")], 1), "the test run is still at work");
        assert!(!awaited(&[shell("npm run dev")], 1), "the server alone is meant to stay");
        assert!(awaited(&[shell("npm test")], 0));
        assert!(!awaited(&[], 0));
        let workflow = BackgroundTask { kind: BackgroundKind::Workflow, ..shell("review") };
        assert!(awaited(&[shell("npm run dev"), workflow], 1));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stopping_a_thread_between_turns_closes_its_native_workflow() {
        use crate::workflows::native;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-native-stop-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("thread-native", &dir, Some("owner"), false);
        let hub = crate::chat::calls::context::tests::hub();
        hub.store.save_bot(&cfg).unwrap();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, Some(false)).await;
        fixture.release_search_path();
        let actor = &mut fixture.actor;
        actor.turn = None;
        let id = actor.cfg.id.clone();
        actor.conn.as_mut().unwrap().sessions.adapter = codync_agent::acp::Adapter::Claude;
        let child = dir.join("review");
        std::fs::create_dir_all(&child).unwrap();
        crate::git::run(&child, &["init", "-b", "feat/review"], Duration::from_secs(10)).await.unwrap();
        let entry =
            hub.store.insert_entry(&actor.lane, EntryKind::Tool, 1, &json!({"input":{"args":{"dir":child}}})).unwrap();
        actor.tools.insert("call".into(), entry.id);
        hears(
            actor,
            json!({"sessionUpdate":"async_task_spawned","asyncTaskId":"review","taskType":"workflow",
            "toolCallId":"call","name":"Review"}),
        )
        .await;
        assert_eq!(native::list(&hub.store, None).unwrap()["runs"][0]["branch"], "feat/review");
        actor.stop().await;
        assert_eq!(hub.runtime(&id).background.len(), 0);
        assert_eq!(native::list(&hub.store, None).unwrap()["runs"][0]["status"], "stopped");
    }

    /// A held turn leaves work running; a free turn comes and goes before the agent begins one of its own about that
    /// work, also on the next host: the agent's is held as the one that started the work was.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_the_agent_begins_itself_is_held_as_the_turn_that_left_its_work() {
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-own-turn-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("thread-own", &dir, Some("owner"), false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let id = actor.cfg.id.clone();
        let own_turn_at = async |actor: &mut Actor| {
            actor.turn = None;
            actor.turn_carried = None;
            actor.hold_turn();
            assert!(!hub.ceilings.holds(&id), "the turn between is free");
            actor.agent_turn_began(OwnTurn::of("own", None)).await;
            hub.ceilings.held(&id).carried
        };
        hub.set_runtime(&id, |r| r.background = vec![shell("build")]);
        actor.turn_carried = Some(Hold::message(Access::Ask));
        actor.hold_turn();
        actor.keep_background_hold();
        assert_eq!(own_turn_at(actor).await, Access::Ask);
        // Nothing runs any more as it ends: the next one starts from nothing.
        hub.set_runtime(&id, |r| r.background.clear());
        actor.agent_turn = None;
        actor.keep_background_hold();
        assert_eq!(own_turn_at(actor).await, Access::Allow);
        assert!(actor.network.asks(), "a card can ask about a domain in the agent's own turn too");
    }

    /// A host that stops in the middle of a turn the agent began by itself leaves its mark for the next one, as what it
    /// is; but a thread's only while its task works, or nobody waits for it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_the_agent_begins_itself_is_marked_as_running_while_someone_waits_for_it() {
        use super::super::{Inflight, resumable};
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-own-mark-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        for (id, bot, marked) in [("own-chat", None, true), ("thread-idle", Some("owner"), false)] {
            let cfg = turbo_cfg(id, &dir, bot, false);
            let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, Some(false)).await;
            let actor = &mut fixture.actor;
            actor.turn = None;
            actor.agent_turn_began(OwnTurn::of("own", Some(SID))).await;
            assert_eq!(resumable(&hub.store, id), marked, "{id}");
            assert_eq!(Inflight::load(&hub.store, id).is_some_and(|turn| turn.own), marked, "{id}");
            actor.finish_turn(&Ok(finished()), None);
            assert!(!resumable(&hub.store, id), "{id}: it is over");
        }
    }

    /// Out of usage, a turn the agent began by itself in the bot's chat goes on with the next agent, held as it was.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_the_agent_begins_itself_keeps_its_hold_on_the_next_agent() {
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-own-turn-{}", uuid::Uuid::new_v4()));
        let mut cfg = turbo_cfg("own-moves", &dir, None, false);
        cfg.fallbacks = vec![crate::store::Fallback {
            backend: cfg.backend.clone(),
            command: Some(format!("python3 -X utf8 -u '{}'", dir.join("turbo_acp.py").display())),
            ..Default::default()
        }];
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        hub.ceilings.hold("own-moves", Hold::message(Access::Ask));
        hub.team.start_turn("own-moves", 3);
        hub.end_turn("own-moves");
        actor.agent_turn_began(OwnTurn::of("own", Some(SID))).await;
        actor.agent_turn = None;

        let limit = RpcError { code: -32603, message: "out of usage".into(), kind: Some("rate_limit".into()) };
        let (done_tx, _done_rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(actor.fall_back(&limit.into(), &done_tx).await, "the next agent takes it");
        assert!(actor.cfg.command.is_some(), "the turn runs on the fallback");
        assert_eq!(hub.ceilings.held("own-moves").carried, Access::Ask);
        assert!(actor.host_turn == Some(HostTurn::Own), "it is still the agent's own turn");
        assert_eq!(hub.team.chain_hops("own-moves"), Some(3), "as far into its chain as it was");
    }

    /// A chain of bots with no message of the user's in between keeps its count through a turn an agent begins by
    /// itself, so the user's limit on rounds still ends it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_the_agent_begins_itself_is_as_far_into_its_chain_as_the_one_before() {
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-own-chain-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("thread-chain", &dir, Some("owner"), false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let id = actor.cfg.id.clone();
        hub.team.start_turn(&id, 3);
        hub.end_turn(&id);
        assert_eq!(hub.team.chain_hops(&id), None, "between turns it sends nothing");
        actor.turn = None;
        actor.agent_turn_began(OwnTurn::of("own", None)).await;
        assert_eq!(hub.team.chain_hops(&id), Some(3));
    }

    /// Work without a message of the user's in between is one chain, whatever each of its turns begins with:
    /// conclusions, a follow-up set in it, a restart in the middle, or its agent by itself.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_chain_counts_on_whatever_starts_its_next_turn() {
        use super::super::Queued;
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-chain-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("chain-counts", &dir, None, false);
        let id = cfg.id.clone();
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg.clone(), &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        hub.store.save_bot(&cfg).expect("saved");
        let (done_tx, _done_rx) = tokio::sync::mpsc::unbounded_channel();
        let into = |actor: &Actor| (actor.turn.is_some(), crate::chat::team::limit::hops(&hub, &id));
        let over = |actor: &mut Actor| {
            hub.end_turn(&id);
            (actor.turn, actor.host_turn, actor.agent_turn) = (None, None, None);
        };

        let report = json!({"task": "t1", "title": "Docs", "outcome": {"Ok": "Written."}, "hops": 3});
        let report = serde_json::from_value(report).expect("a report");
        crate::chat::team::conclusion::report_home(&hub, &id, None, &report);
        actor.queue.push_back(Queued::Records);
        Box::pin(actor.next_in_queue(&done_tx)).await;
        assert_eq!(into(actor), (true, 3), "as far as what it reads");
        let wait = json!({"minutes": 1, "note": "Check the build"});
        let set = hub.routines.follow_up(&hub, &id, &id, &wait).expect("set");
        over(actor);
        actor.agent_turn_began(OwnTurn::of("own", Some(SID))).await;
        assert_eq!(into(actor), (true, 3), "begun by its agent");
        over(actor);

        // What the user asks in between is a chain of its own.
        let lane = actor.lane.clone();
        actor.turn_hops = 0;
        actor.start_turn(lane.clone(), &[], "hello", false, &done_tx).await.expect("starts");
        assert_eq!(into(actor), (true, 0));
        over(actor);
        let set = set["followUp"]["id"].as_str().expect("its id").to_owned();
        actor.queue.push_back(Queued::FollowUp(set));
        Box::pin(actor.next_in_queue(&done_tx)).await;
        assert_eq!(into(actor), (true, 3), "the follow-up set in it");
        // The host stops there, and the next one resumes it from its row.
        over(actor);
        actor.turn_hops = 0;
        Box::pin(actor.resume_interrupted(lane, &done_tx)).await;
        assert_eq!(into(actor), (true, 3), "cut off by a restart");
    }

    /// A side on a page has a session for each round. A turn its agent begins in that of a round that is over is stopped:
    /// it is no part of the turn that runs by then, nor of the round that is open.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_begun_for_a_round_that_is_over_is_stopped() {
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::store::rounds::{Levels, RoundState};
        use crate::store::{BotConfig, BotKind, Conversation};
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-own-round-{}", uuid::Uuid::new_v4()));
        let hub = hub();
        for (id, name) in [("ada", "Ada"), ("bo", "Bo")] {
            hub.store.save_bot(&bot(id, name, "/tmp")).expect("saved");
        }
        let page = BotConfig {
            kind: BotKind::Group,
            members: vec!["ada".into(), "bo".into()],
            conversation: Some(Conversation::default()),
            ..bot("page", "Ada and Bo", "/tmp")
        };
        hub.store.save_bot(&page).expect("saved");
        let cfg = turbo_cfg(&crate::chat::group::chats::id("page", "bo"), &dir, Some("bo"), false);
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        // Bo had a turn in the round that is open, in another session than the fixture's.
        hub.change_rounds(|c| {
            let (round, _) = c.join("page", "ada", &Levels::default())?;
            c.side("page", round.n, "bo", |_, state| state.turns = 1)
        })
        .expect("a round");
        let now = "the open round's";
        actor.session_id = Some(now.into());
        for running in [Some(1), None] {
            actor.turn = running;
            actor.agent_turn_began(OwnTurn::of("own", Some(SID))).await;
            assert!(actor.agent_turn.is_none() && actor.active_group.is_none() && actor.turn == running);
        }
        actor.agent_turn_began(OwnTurn::of("own", Some(now))).await;
        assert!(actor.active_group.is_some(), "one for the open round is a turn of it");
        // Each session counts its own turns: the one that was stopped ended, not this.
        assert!(!actor.agent_turn.as_ref().is_some_and(|turn| turn.is(&OwnTurn::of("own", Some(SID)))));
        assert!(actor.agent_turn.as_ref().is_some_and(|turn| turn.is(&OwnTurn::of("own", Some(now)))));

        (actor.agent_turn, actor.active_group, actor.turn) = (None, None, None);
        hub.change_rounds(|c| {
            let mut round = c.open_round("page")?.expect("open");
            round.state = RoundState::Settled;
            c.save_round(&round)
        })
        .expect("over");
        actor.agent_turn_began(OwnTurn::of("next", Some(now))).await;
        assert!(actor.agent_turn.is_none() && actor.turn.is_none(), "nobody waits for what it says");
        let stopped = wait_for_calls(&fixture.log, "session/cancel", 3, "turns that are stopped").await;
        let sessions: Vec<_> = stopped.iter().map(|call| call["params"]["sessionId"].as_str()).collect();
        assert_eq!(sessions, [Some(SID), Some(SID), Some(now)]);
    }

    /// A bot in its own chat, at rest, whose agent is `name`, and where the ends of its turns go.
    #[cfg(unix)]
    async fn at_rest(id: &str, name: &str) -> (TurboFixture, Ends) {
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-{id}-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let mut cfg = turbo_cfg(id, &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub, cfg, &dir, codync_network::Access::Allow, Some(false)).await;
        let ends = tokio::sync::mpsc::unbounded_channel();
        fixture.actor.done_tx = Some(ends.0.clone());
        let conn = fixture.actor.conn.as_mut().expect("connected");
        conn.sessions.name = Some(name.into());
        conn.loaded.insert(SID.into(), Instant::now());
        conn.mode_set.insert(SID.into());
        (fixture, ends)
    }

    #[cfg(unix)]
    type Ends = (tokio::sync::mpsc::UnboundedSender<Done>, tokio::sync::mpsc::UnboundedReceiver<Done>);

    /// The agent begins its turn `id` by itself: towards a goal, or (`turn`) about work it left in the background.
    #[cfg(unix)]
    async fn begins(fixture: &mut TurboFixture, id: &str, kind: &str) {
        let update = json!({"sessionUpdate": "async_task_spawned", "asyncTaskId": id, "taskType": kind, "name": id});
        hears(&mut fixture.actor, update).await;
    }

    /// The agent's next message says that it began a turn by itself in `session`, having answered the prompt
    /// `answered`: whether that turn waits for the end of the chat's.
    #[cfg(unix)]
    async fn next_waits(actor: &mut Actor, session: &str, kind: TaskKind, answered: Option<i64>) -> bool {
        let comes = Incoming::OwnTurn { session: Some(session.into()), kind, answered };
        actor.on_incoming(Some(comes)).await;
        actor.ending == Ending::NextWaits
    }

    /// The agent tells that its own turn `id` was stopped.
    #[cfg(unix)]
    async fn tells_stopped(fixture: &mut TurboFixture, id: &str) {
        let update = json!({"sessionUpdate": "async_task_state_update", "asyncTaskId": id, "state": "stopped"});
        hears(&mut fixture.actor, update).await;
    }

    /// The agent's own turn `id` was stopped, and the chat's turn ends with it.
    #[cfg(unix)]
    async fn ends(fixture: &mut TurboFixture, ends: &mut Ends, id: &str) {
        tells_stopped(fixture, id).await;
        finish(fixture, &ends.0, &mut ends.1).await;
    }

    /// How many events `name` the host sent; once per fixture.
    #[cfg(unix)]
    fn sent(fixture: &TurboFixture, name: &str) -> usize {
        let events = analytics::tests::drained(&fixture.actor.hub);
        events.iter().filter(|event| event["event"] == name).count()
    }

    /// A turn on a prompt of the host's own, which its agent has answered but the host hasn't read yet.
    #[cfg(unix)]
    async fn hosts_own_turn(fixture: &mut TurboFixture, ends: &Ends) {
        let lane = fixture.actor.lane.clone();
        fixture.actor.start_turn(lane, &[], "what came of it", false, &ends.0).await.expect("the turn starts");
    }

    #[cfg(unix)]
    fn stopped_lines(actor: &Actor) -> usize {
        let entries = actor.hub.store.history(&actor.cfg.id, i64::MAX, 50).expect("the chat");
        entries.iter().filter(|e| e.data["text"] == "Stopped.").count()
    }

    /// Between two rounds nothing runs that a Stop could end: it holds for those that begin after it, until the user
    /// writes again.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_round_that_begins_after_a_stop_is_stopped_at_once() {
        let (mut fixture, mut done) = at_rest("goal-stop", "qwen-code").await;
        fixture.actor.stop().await;
        let told = wait_for_calls(&fixture.log, "session/cancel", 0, "those so far").await;
        assert!(told.is_empty(), "nothing runs, and Codex would take it for the next message's");
        for round in 1..=3 {
            let id = format!("r{round}");
            begins(&mut fixture, &id, "goal").await;
            wait_for_calls(&fixture.log, "session/cancel", round, "the round is stopped").await;
            ends(&mut fixture, &mut done, &id).await;
            assert!(fixture.actor.turn.is_none(), "the bot is idle again");
            assert_eq!(stopped_lines(&fixture.actor), 1, "one Stop, one line");
        }

        hosts_own_turn(&mut fixture, &done).await;
        finish(&mut fixture, &done.0, &mut done.1).await;
        begins(&mut fixture, "r4", "goal").await;
        assert!(fixture.actor.stop_requested, "news of the host's own doesn't take the goal up again");
        ends(&mut fixture, &mut done, "r4").await;

        let lane = fixture.actor.lane.clone();
        fixture.actor.start_turn(lane, &["m1".into()], "go on", false, &done.0).await.expect("the message goes out");
        finish(&mut fixture, &done.0, &mut done.1).await;
        begins(&mut fixture, "r5", "goal").await;
        assert!(fixture.actor.agent_turn.is_some() && !fixture.actor.stop_requested, "a message does");
        assert_eq!(sent(&fixture, "own_turn_after_stop"), 1, "told to stop in two, the agent began a third");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stop_leaves_other_goals_and_reports_on_background_work_alone() {
        let (mut fixture, mut done) = at_rest("goal-others", "qwen-code").await;
        fixture.actor.session_id = Some("the session before".into());
        fixture.actor.stop().await;
        fixture.actor.session_id = Some(SID.into());
        begins(&mut fixture, "r1", "goal").await;
        assert!(!fixture.actor.stop_requested, "another session's goal");
        ends(&mut fixture, &mut done, "r1").await;

        fixture.actor.stop().await;
        begins(&mut fixture, "t1", "turn").await;
        assert!(fixture.actor.agent_turn.is_some() && !fixture.actor.stop_requested, "it reports on its work");
    }

    /// The agent ended one round and began the next as the Stop was on its way: that one goes on in the turn that ends.
    /// Qwen Code also drops a cancel that comes before its round runs, and a short round is over before the next one comes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_round_that_goes_on_in_a_turn_being_stopped_is_told_until_it_ends() {
        let (mut fixture, mut done) = at_rest("goal-crossed", "qwen-code").await;
        begins(&mut fixture, "r1", "goal").await;
        fixture.actor.stop().await;
        wait_for_calls(&fixture.log, "session/cancel", 1, "the round is stopped").await;
        tells_stopped(&mut fixture, "r1").await;
        begins(&mut fixture, "r2", "goal").await;
        finish(&mut fixture, &done.0, &mut done.1).await;
        for told in 2..=3 {
            fixture.actor.tend_own_turn().await;
            wait_for_calls(&fixture.log, "session/cancel", told, "so is the next").await;
        }
        ends(&mut fixture, &mut done, "r2").await;
        begins(&mut fixture, "r3", "goal").await;
        ends(&mut fixture, &mut done, "r3").await;
        assert!(fixture.actor.turn.is_none());
        assert_eq!(stopped_lines(&fixture.actor), 1);
        assert_eq!(sent(&fixture, "own_turn_after_stop"), 0, "two rounds after it are no goal that goes on");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_the_agent_begins_behind_the_prompts_answer_is_one_of_its_own() {
        let (mut fixture, mut done) = at_rest("behind-answer", "qwen-code").await;
        hosts_own_turn(&mut fixture, &done).await;
        let actor = &mut fixture.actor;
        let prompt = actor.prompt_id.expect("a prompt runs");
        for (session, answered) in [(SID, None), (SID, Some(prompt - 1)), ("a routine's", Some(prompt))] {
            assert!(!next_waits(actor, session, TaskKind::Goal, answered).await, "{session} {answered:?}");
        }
        actor.cfg.thread_of = Some("owner".into());
        assert!(!next_waits(actor, SID, TaskKind::Goal, Some(prompt)).await, "a thread's task goes on in its turn");
        actor.cfg.thread_of = None;

        assert!(next_waits(actor, SID, TaskKind::Goal, Some(prompt)).await);
        assert!(actor.owes_own_turn(), "a rebase, which would stop the agent, waits for it");
        finish(&mut fixture, &done.0, &mut done.1).await;
        assert!(fixture.actor.turn.is_none() && fixture.actor.ending == Ending::No, "over, and the next is read");
        begins(&mut fixture, "r1", "goal").await;
        assert!(matches!(fixture.actor.agent_turn, Some(AgentTurn::Own(_))));
    }

    /// A workflow step's turn runs in a session of its own, and the chat shows no turn its agent begins there.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_the_agent_begins_behind_a_workflow_steps_answer_holds_nothing_up() {
        let (mut fixture, done) = at_rest("behind-step", "qwen-code").await;
        hosts_own_turn(&mut fixture, &done).await;
        let actor = &mut fixture.actor;
        actor.session_id = Some("the chat's".into());
        let prompt = actor.prompt_id;
        assert!(!next_waits(actor, SID, TaskKind::Goal, prompt).await);
        assert!(!actor.owes_own_turn(), "a rebase needn't wait for it");
    }

    /// An agent whose sandbox puts its locked paths back after a turn stops with it, but not in the middle of its next.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_agent_that_stops_with_its_turn_stops_after_the_one_it_began_behind_it() {
        let (mut fixture, mut done) = at_rest("behind-locked", "qwen-code").await;
        let folder = std::path::PathBuf::from(&fixture.actor.cfg.cwd);
        let settings = folder.join("settings.json");
        std::fs::write(&settings, "{}").expect("a locked file");
        let locks = codync_sandbox::Snapshot::take(&[settings], &[folder]).expect("copied");
        fixture.actor.conn.as_mut().expect("connected").locks = Some(std::sync::Arc::new(locks));
        hosts_own_turn(&mut fixture, &done).await;
        let prompt = fixture.actor.prompt_id;
        assert!(next_waits(&mut fixture.actor, SID, TaskKind::Goal, prompt).await);
        finish(&mut fixture, &done.0, &mut done.1).await;
        assert!(fixture.actor.conn.is_some(), "the agent is in its next turn");
        begins(&mut fixture, "r1", "goal").await;
        ends(&mut fixture, &mut done, "r1").await;
        assert!(fixture.actor.conn.is_none());
    }

    /// Qwen Code begins a round as it ends the last. A message that waits goes out between the two, and the round goes
    /// on in its turn.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_round_behind_the_last_ones_end_waits_for_the_message() {
        let (mut fixture, mut done) = at_rest("behind-round", "qwen-code").await;
        begins(&mut fixture, "r1", "goal").await;
        assert!(!next_waits(&mut fixture.actor, SID, TaskKind::Goal, None).await, "the first still runs");
        writes(&mut fixture.actor, "and this");
        tells_stopped(&mut fixture, "r1").await;
        assert!(next_waits(&mut fixture.actor, SID, TaskKind::Goal, None).await);
        finish(&mut fixture, &done.0, &mut done.1).await;
        assert!(fixture.actor.queue.is_empty() && fixture.actor.prompt_id.is_some(), "the message went out");
        begins(&mut fixture, "r2", "goal").await;
        assert!(matches!(fixture.actor.agent_turn, Some(AgentTurn::Joined(_))));
        assert_eq!(sent(&fixture, "own_turn_before_message"), 0);
    }

    /// Stopped in the turn that ends, a goal's next round is told so there; a report on background work still shows.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_round_behind_a_stopped_one_is_stopped_with_it() {
        let (mut fixture, _done) = at_rest("behind-stop", "qwen-code").await;
        begins(&mut fixture, "r1", "goal").await;
        fixture.actor.stop().await;
        tells_stopped(&mut fixture, "r1").await;
        assert!(!next_waits(&mut fixture.actor, SID, TaskKind::Goal, None).await);
        assert!(next_waits(&mut fixture.actor, SID, TaskKind::Turn, None).await);
    }

    /// In a thread, whose agent goes on in the turn of its task, a message may wait for more rounds.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_message_two_of_the_agents_turns_went_ahead_of_is_counted_once() {
        let (mut fixture, _done) = at_rest("passed-message", "qwen-code").await;
        fixture.actor.cfg.thread_of = Some("owner".into());
        begins(&mut fixture, "r1", "goal").await;
        begins(&mut fixture, "r2", "goal").await;
        writes(&mut fixture.actor, "and this");
        begins(&mut fixture, "r3", "goal").await;
        assert_eq!(fixture.actor.passed_message, 1, "sent as the last one ended, it may wait for one");
        begins(&mut fixture, "r4", "goal").await;
        begins(&mut fixture, "r5", "goal").await;
        assert_eq!(sent(&fixture, "own_turn_before_message"), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_ahead_of_one_message_isnt_counted_for_the_next() {
        let (mut fixture, mut done) = at_rest("passed-next", "codync-codex").await;
        for (message, first, second) in [("one", "r1", "r2"), ("two", "r3", "r4")] {
            begins(&mut fixture, first, "goal").await;
            writes(&mut fixture.actor, message);
            begins(&mut fixture, second, "goal").await;
            ends(&mut fixture, &mut done, second).await;
            assert!(fixture.actor.queue.is_empty() && fixture.actor.prompt_id.is_some(), "the message went out");
            finish(&mut fixture, &done.0, &mut done.1).await;
        }
        assert_eq!(sent(&fixture, "own_turn_before_message"), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rounds_a_stop_ends_as_they_begin_arent_counted_ahead_of_a_message() {
        let (mut fixture, _done) = at_rest("passed-stopped", "codync-codex").await;
        begins(&mut fixture, "r1", "goal").await;
        fixture.actor.stop().await;
        writes(&mut fixture.actor, "and this");
        for round in ["r2", "r3"] {
            begins(&mut fixture, round, "goal").await;
        }
        assert_eq!(sent(&fixture, "own_turn_before_message"), 0);
    }

    /// Codex's adapter tells that a stopped turn ended once what it ran has, and Codex may have begun the next by then.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_round_told_before_the_last_ones_end_is_the_one_that_ends_the_turn() {
        let (mut fixture, mut done) = at_rest("goal-overlap", "codync-codex").await;
        begins(&mut fixture, "r1", "goal").await;
        begins(&mut fixture, "r2", "goal").await;
        tells_stopped(&mut fixture, "r1").await;
        assert!(fixture.actor.agent_turn.is_some(), "the second runs");
        ends(&mut fixture, &mut done, "r2").await;
        assert!(fixture.actor.turn.is_none(), "the bot is idle");
    }

    /// *New session* or a rewind right between two rounds, then a message: the goal of the session left shows in no chat,
    /// so nobody could stop it later.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_goal_in_a_session_left_between_two_rounds_ends_there() {
        for (agent, ends_it, rewinds) in [
            ("qwen-code", "session/cancel", false),
            ("qwen-code", "session/cancel", true),
            ("OpenCode", "session/close", false),
        ] {
            let (mut fixture, done) = at_rest("goal-left", agent).await;
            let lane = fixture.actor.lane.clone();
            let said = fixture.actor.hub.add_entry(&lane, EntryKind::User, 1, &json!({"text": "all of it"}));
            let entry_id = said.expect("the user's message").id;
            let (reply, _rewound) = tokio::sync::oneshot::channel();
            let leaves = if rewinds { Cmd::Rewind { entry_id, folder: false, reply } } else { Cmd::NewSession };
            fixture.actor.on_cmd(leaves, &done.0).await;
            assert_eq!(fixture.actor.session_id, None, "{agent}'s session is left");
            fixture.actor.set_session(None, Some("next"));
            let conn = fixture.actor.conn.as_mut().expect("connected");
            conn.loaded.insert("next".into(), Instant::now());
            conn.mode_set.insert("next".into());
            fixture
                .actor
                .start_turn(lane, &["m1".into()], "go on", false, &done.0)
                .await
                .expect("the message goes out");
            fixture.actor.agent_turn_began(OwnTurn::goal("r1", Some(SID))).await;
            let ended = wait_for_calls(&fixture.log, ends_it, 1, "the round is stopped").await;
            assert_eq!(ended[0]["params"]["sessionId"], SID);
            assert!(fixture.actor.agent_turn.is_none() && !fixture.actor.stop_requested, "the message's turn goes on");
            fixture.release_search_path();
        }
    }

    /// News of the host's own (a task that ended) may have its agent take the goal up again before that turn is over.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_round_that_goes_on_in_a_turn_of_the_hosts_own_ends_without_it() {
        let (mut fixture, mut done) = at_rest("goal-in-news", "codync-codex").await;
        fixture.actor.stop().await;
        hosts_own_turn(&mut fixture, &done).await;
        begins(&mut fixture, "r1", "goal").await;
        finish(&mut fixture, &done.0, &mut done.1).await;
        fixture.actor.tend_own_turn().await;
        wait_for_calls(&fixture.log, "session/cancel", 1, "the round is stopped").await;
        ends(&mut fixture, &mut done, "r1").await;
        assert!(fixture.actor.turn.is_none());
        assert_eq!(stopped_lines(&fixture.actor), 0, "the news was told: nobody stopped that");
    }

    /// That the user has to stop a round again counts their Stop before it as lost.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stop_pressed_again_in_a_round_counts_the_last_one_as_lost() {
        let (mut fixture, mut done) = at_rest("goal-lost-stop", "qwen-code").await;
        fixture.actor.stop().await;
        hosts_own_turn(&mut fixture, &done).await;
        begins(&mut fixture, "r1", "goal").await;
        finish(&mut fixture, &done.0, &mut done.1).await;
        for _ in 1..=2 {
            fixture.actor.stop().await;
        }
        assert_eq!(sent(&fixture, "stop_between_rounds_lost"), 1, "once, however often it is pressed then");
    }

    /// OpenCode said that its goal is active before the host closed the session, which ended it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_goal_told_before_its_session_closed_holds_the_bot_no_longer() {
        let (mut fixture, mut done) = at_rest("goal-closed", "OpenCode").await;
        let goal = || OwnTurn::goal("opencode/goal", Some(SID));
        fixture.actor.agent_turn_began(goal()).await;
        fixture.actor.stop().await;
        wait_for_calls(&fixture.log, "session/close", 1, "the session closes").await;
        fixture.actor.agent_turn_began(goal()).await;
        finish(&mut fixture, &done.0, &mut done.1).await;
        assert!(fixture.actor.turn.is_none(), "the bot is idle");
    }

    #[test]
    fn a_joined_turn_that_failed_fails_the_prompt_it_joined() {
        let ok = || Ok(json!({"stopReason": "end_turn"}));
        let failed = joined_end(ok(), Some(anyhow::anyhow!("its agent's turn failed")));
        assert_eq!(failed.unwrap_err().to_string(), "its agent's turn failed");
        assert_eq!(joined_end(ok(), None).unwrap()["stopReason"], "end_turn");
        let prompt_failed = joined_end(Err(anyhow::anyhow!("prompt")), Some(anyhow::anyhow!("joined")));
        assert_eq!(prompt_failed.unwrap_err().to_string(), "prompt", "the prompt's own failure stays");
    }
}
