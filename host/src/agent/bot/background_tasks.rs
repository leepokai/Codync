//! What an agent does between the host's prompts. A bot's own chat hears only of the turns its agent begins by itself
//! (`Background::OwnTurns`), each a turn of the chat's, whose last message is the reply. The rest is a thread's:
//! what its agent reports running apart from its turn ([`Event::Task`], `Background::Reported`): a command
//! or a workflow it started in the background, a monitor. Its task waits on that work between turns, the list shows
//! in the thread, and the turn the agent begins by itself once such work ends is a turn of the thread's, whose last
//! message is the task's report when nothing else still runs.

use super::cmd::HostTurn;
use super::{Actor, Done, UnpreparedReopen, inflight};
use crate::LockExt;
use crate::analytics::{self, Event as Analytics};
use crate::chat::team::Hold;
use crate::chat::work::{self, PendingReport, SettleWhy};
use crate::hub::{BackgroundKind, BackgroundOrigin, BackgroundTask, BotStatus, TrackedBackgroundTask};
use crate::store::Lane;
use codync_agent::acp::RpcError;
use codync_agent::events::{Task, TaskChange, TaskEnd, TaskKind};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long after its background work ended a thread's agent has to begin its own turn about it before the host asks
/// for the report (`work::settle`); `CODYNC_OWN_TURN_WAIT_SECS` sets it for the end-to-end test.
fn own_turn_wait() -> Duration {
    static SET: std::sync::LazyLock<Duration> = std::sync::LazyLock::new(|| {
        std::env::var("CODYNC_OWN_TURN_WAIT_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .map_or(Duration::from_mins(1), Duration::from_secs)
    });
    *SET
}

/// A turn the agent began by itself, by the adapter's id for it.
pub(super) enum AgentTurn {
    /// No turn of the thread ran: it is one, and its end ends it.
    Own { session: String, id: String },
    /// A turn of the thread ran: that turn goes on with it, and ends once both have (`turn_ended`).
    Joined { session: String, id: String },
}

impl AgentTurn {
    fn matches(&self, scope: Option<&str>, task: &str) -> bool {
        match self {
            Self::Own { session, id } | Self::Joined { session, id } => {
                scope == Some(session.as_str()) && task == id.as_str()
            }
        }
    }
}

impl Actor {
    /// Apply a background report and return whether it changed the work we track.
    pub(super) async fn on_task(&mut self, task: Task, session: Option<&str>) -> bool {
        let session = session.filter(|sid| !sid.is_empty());
        let failure = task.failure();
        let Task { id, change, .. } = task;
        match change {
            TaskChange::Started { kind: TaskKind::Turn, .. } => self.agent_turn_began(id, session),
            TaskChange::Started { kind, name, description, .. } => {
                let kind = kind_of(kind);
                let activity = description.filter(|d| *d != name);
                let task = BackgroundTask { id, kind, name, activity, started_at: crate::store::now_ms() };
                let mut started = false;
                self.hub.set_runtime(&self.cfg.id, |r| {
                    if r.background.iter().any(|t| {
                        !t.is_detached() && t.task.id == task.id && (session.is_none() || t.session() == session)
                    }) {
                        return;
                    }
                    let origin =
                        session.map_or(BackgroundOrigin::Unscoped, |sid| BackgroundOrigin::Session(sid.to_owned()));
                    r.background.push(TrackedBackgroundTask::new(task, origin));
                    started = true;
                });
                if started {
                    self.capture(kind, "started");
                }
                started
            }
            TaskChange::Progress { activity: Some(activity) } => {
                let mut changed = false;
                self.hub.set_runtime(&self.cfg.id, |r| {
                    if let Some(task) = reported_job(&r.background, session, &id).map(|at| &mut r.background[at].task)
                        && task.activity.as_ref() != Some(&activity)
                    {
                        task.activity = Some(activity);
                        changed = true;
                    }
                });
                changed
            }
            TaskChange::Ended(end) if self.agent_turn.as_ref().is_some_and(|t| t.matches(session, &id)) => {
                self.agent_turn_ended(end, failure);
                true
            }
            TaskChange::Ended(end) => {
                if self
                    .conn
                    .as_mut()
                    .is_some_and(|c| c.independent_turns.remove(&(session.map(str::to_owned), id.clone())))
                {
                    self.idle_from_now();
                    self.sync_independent_reply();
                    true
                } else {
                    self.background_ended(session, &id, end).await
                }
            }
            _ => false,
        }
    }

    /// Whether the agent still runs something it reported, or a turn it began by itself.
    pub(super) fn runs_in_background(&self) -> bool {
        self.independent_reply_active() || self.runs_other_background_work()
    }

    fn independent_reply_active(&self) -> bool {
        self.conn.as_ref().is_some_and(|c| !c.independent_turns.is_empty())
    }

    fn runs_other_background_work(&self) -> bool {
        self.agent_turn.is_some() || !self.hub.runtime(&self.cfg.id).background.is_empty()
    }

    pub(super) fn sync_independent_reply(&self) {
        let active = self.independent_reply_active();
        if active == self.hub.runtime(&self.cfg.id).independent_reply {
            return;
        }
        self.hub.set_runtime(&self.cfg.id, |r| r.independent_reply = active);
        if !active
            && self.turn.is_none()
            && let Some(owner) = self.cfg.thread_of.as_deref().filter(|_| self.cfg.in_box())
            && !work::defer_replay_dispatch(&self.hub, &self.cfg.id)
        {
            work::dispatch(&self.hub, owner);
        }
    }

    /// Whether a turn that ends now leaves its task waiting on what the agent reports running.
    pub(super) async fn waits_on_background(&self) -> bool {
        self.waits_on_jobs(&self.hub.runtime(&self.cfg.id).background).await
    }

    /// Read what listens at each decision: a server can start or stop listening while its command runs.
    pub(super) async fn waits_on_jobs(&self, background: &[TrackedBackgroundTask]) -> bool {
        if background.is_empty() || awaited(background, usize::MAX) {
            return !background.is_empty();
        }
        awaited(background, self.hub.dev_servers.agent_serving_commands(&self.cfg.id).await)
    }

    async fn awaits_background(&self) -> bool {
        self.agent_turn.is_some() || self.waits_on_background().await
    }

    /// The work and its pending report keep the turn's hold; an independent reply belongs to another session.
    pub(super) fn keep_background_hold(&self) {
        if !self.cfg.is_thread() {
            return;
        }
        let (store, id) = (&self.hub.store, &self.cfg.id);
        let runtime = self.hub.runtime(id);
        let hold = if self.agent_turn.is_some() || !runtime.background.is_empty() || runtime.pending_report.is_some() {
            inflight::background_hold(store, id).joined(self.hub.ceilings.held(id))
        } else {
            Hold::FREE
        };
        if let Err(error) = inflight::keep_background_hold(store, id, hold) {
            tracing::warn!(bot = %id, error = format!("{error:#}"), "couldn't keep what holds background work");
        }
    }

    async fn background_ended(&mut self, session: Option<&str>, id: &str, end: TaskEnd) -> bool {
        let now = Instant::now();
        let mut background = self.hub.runtime(&self.cfg.id).background;
        // An end the adapter reports twice (with its output file the second time) is one.
        let Some(at) = ended_job(&background, session, id) else { return false };
        let job = background.remove(at);
        if let Some(session) = job.session() {
            for legacy in background
                .iter_mut()
                .filter(|other| other.task.id == id && other.origin == BackgroundOrigin::Legacy && !other.is_detached())
            {
                legacy.completed_sessions.insert(session.to_owned());
            }
        }
        let deferred_by_workflow = self.turn.is_some() && self.is_separate_workflow();
        let needs_report = self.turn.is_none() || deferred_by_workflow;
        let report = if needs_report {
            let (why, due) = if matches!(end, TaskEnd::Stopped | TaskEnd::Lost) && !self.held() {
                (SettleWhy::BackgroundStopped, now)
            } else {
                (SettleWhy::BackgroundEnded, now + own_turn_wait())
            };
            work::pending_report(&self.hub, &self.cfg, why, due, deferred_by_workflow)
        } else {
            None
        };
        let last_work_ended = needs_report && !self.waits_on_jobs(&background).await;
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.background = background;
            if last_work_ended {
                r.pending_report = report;
            }
        });
        self.capture(job.task.kind, end.as_str());
        if session.is_some() && job.origin == BackgroundOrigin::Legacy {
            analytics::capture(&self.hub, Analytics::ThreadBackgroundLegacyEndRecovered, serde_json::Map::new());
        }
        self.idle_from_now();
        self.rebase_input();
        self.check_rebase(analytics::RebaseCause::BackgroundEnd).await;
        self.tend_own_turn().await;
        true
    }

    /// Ask through the normal scheduler, leaving the request pending while other work or a reply still runs.
    pub(super) async fn tend_own_turn(&mut self) {
        let Some(report) = self.hub.runtime(&self.cfg.id).pending_report.filter(|report| report.due <= Instant::now())
        else {
            return;
        };
        if self.report_blocked() || self.independent_reply_active() {
            return;
        }
        if self.awaits_background().await {
            // When listeners can't be read, keep the wait armed for the next check.
            self.hub.set_runtime(&self.cfg.id, |runtime| {
                if let Some(pending) = &mut runtime.pending_report
                    && *pending == report
                {
                    pending.due = Instant::now() + own_turn_wait();
                }
            });
            return;
        }
        if work::settle_pending(&self.hub, &self.cfg, &report) {
            self.hub.set_runtime(&self.cfg.id, |runtime| {
                if runtime.pending_report.as_ref() == Some(&report) {
                    runtime.pending_report = None;
                }
            });
        }
    }

    fn report_blocked(&self) -> bool {
        self.turn.is_some()
            || !self.queue.is_empty()
            || self.handoff_end.is_some()
            || work::replay_holds_dispatch(&self.hub, &self.cfg.id)
            || self.held()
    }

    /// A turn the agent began by itself joins the turn in its session, or starts one in the chat when idle.
    /// Other sessions' replies keep the agent alive without becoming part of that turn.
    fn agent_turn_began(&mut self, id: String, session: Option<&str>) -> bool {
        let Some(conn) = &mut self.conn else { return false };
        let in_chat = !self.cfg.is_thread();
        let main = session.is_some() && session == self.session_id.as_deref();
        let expected = if self.turn.is_some() { &self.turn_session } else { &self.session_id };
        let key = (session.map(str::to_owned), id.clone());
        if conn.independent_turns.contains(&key) {
            return false;
        }
        let current = session.filter(|sid| {
            (!in_chat || main)
                && Some(*sid) == expected.as_deref()
                && !matches!(&conn.unprepared_reopen, Some(UnpreparedReopen::Close(unprepared)) if unprepared.as_str() == *sid)
        });
        let Some(current) = current else {
            let added = conn.independent_turns.insert(key);
            if in_chat {
                self.own_turn_unshown(if main { "busy" } else { "other_session" });
            }
            self.sync_independent_reply();
            return added;
        };
        if self.agent_turn.as_ref().is_some_and(|turn| turn.matches(session, &id)) {
            return false;
        }
        self.hub.set_runtime(&self.cfg.id, |r| r.pending_report = None);
        if self.turn.is_some() {
            self.agent_turn = Some(AgentTurn::Joined { session: current.to_owned(), id });
            return true;
        }
        // It goes on with what the turns before it read and left running, so it is held as they were, and to the rules
        // as they are now.
        let left = inflight::background_hold(&self.hub.store, &self.cfg.id);
        self.turn_carried = Some(left.joined(self.hub.ceilings.held(&self.cfg.id)));
        self.hold_turn();
        self.own_turn_unheld = self.hub.ceilings.holds(&self.cfg.id);
        self.side_turn_began("self");
        if in_chat {
            self.lane = Lane::main(&self.cfg.id);
            self.host_turn = Some(HostTurn::Own);
        } else {
            *self.thread_turn.locked() = Some(Arc::new(()));
        }
        let turn = self.hub.store.max_turn(&self.lane.chat) + 1;
        self.turn = Some(turn);
        self.network.turn_began();
        self.agent_turn = Some(AgentTurn::Own { session: current.to_owned(), id });
        self.turn_session = Some(current.to_owned());
        self.turn_text = None;
        self.turn_entries.clear();
        self.turn_all_entries.clear();
        self.turn_call = None;
        self.reset_turn_state();
        self.turn_turbo = self.conn.as_ref().is_some_and(|c| c.turbo);
        self.relay_own_turn();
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
        true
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
        let done = match end {
            TaskEnd::Completed | TaskEnd::Stopped => Ok(json!({"stopReason": "end_turn"})),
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
        self.end_agent_turn(done, end == TaskEnd::Completed);
    }

    /// No prompt answers a turn the agent began by itself, so it ends here, with `own`: one it began with no turn of
    /// the thread's running; one it joined ends as the prompt did, once that has (still none while the prompt runs),
    /// failed when it failed (`joined_failure`).
    fn end_agent_turn(&mut self, own: Done, completed: bool) {
        let (done, completed) = match self.agent_turn.take() {
            Some(AgentTurn::Own { .. }) => (Some(own), completed),
            Some(AgentTurn::Joined { .. }) => {
                if let Err(error) = own {
                    self.joined_failure.get_or_insert(error);
                }
                (self.held_done.take(), false)
            }
            None => return,
        };
        let Some(done) = done else { return };
        if let Some(end) = &mut self.handoff_end {
            end.done = Some((done, completed));
        } else if let Some(done_tx) = &self.done_tx {
            let _ = done_tx.send(done);
        }
    }

    /// The agent stopped (or crashed): the work it ran in the background is gone with it, and so is a turn it began
    /// by itself. Between turns, the task that waited on that work fails.
    pub(super) fn background_lost(&mut self) {
        self.end_agent_turn(Err(anyhow::anyhow!("its agent stopped")), false);
        if self.hub.runtime(&self.cfg.id).background.is_empty() {
            return;
        }
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.background.clear();
            r.pending_report = None;
        });
        if self.turn.is_none() {
            let why = "its agent stopped while its background work still ran".to_owned();
            self.turn_over(work::Outcome::Failed(work::Failure::Agent, why));
        }
    }

    /// The agent's own turn on a held side session: its live session takes the hold now, as a queued turn's does before
    /// it starts, since the mode it was left in may approve tools by itself. A Turbo process can't be lowered: it is
    /// retired, which ends the turn; a session that doesn't switch in time is stopped.
    pub(super) async fn hold_own_turn(&mut self) {
        if !std::mem::take(&mut self.own_turn_unheld) || !matches!(self.agent_turn, Some(AgentTurn::Own { .. })) {
            return;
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
        self.capture_background(kind, outcome, false);
    }

    pub(super) fn capture_detached_completion(&self, queued_due_report: Option<&PendingReport>, gave_up: bool) {
        let deferred = queued_due_report.is_some_and(|report| {
            self.independent_reply_active()
                && self.agent_turn.is_none()
                && !self.report_blocked()
                && report.can_request(&self.hub, &self.cfg)
        });
        self.capture_background(BackgroundKind::Other, if gave_up { "gave_up" } else { "completed" }, deferred);
    }

    fn capture_background(&self, kind: BackgroundKind, outcome: &str, report_deferred_by_independent_reply: bool) {
        let mut properties = json!({"agent": self.cfg.backend, "kind": kind, "outcome": outcome})
            .as_object()
            .cloned()
            .unwrap_or_default();
        if report_deferred_by_independent_reply {
            properties.insert("report_deferred_by_independent_reply".into(), true.into());
        }
        analytics::capture(&self.hub, Analytics::ThreadBackground, properties);
    }
}

fn jobs_with_id<'a>(
    background: &'a [TrackedBackgroundTask],
    id: &'a str,
) -> impl Iterator<Item = (usize, &'a TrackedBackgroundTask)> {
    background.iter().enumerate().filter(move |(_, t)| !t.is_detached() && t.task.id == id)
}

fn reported_job(background: &[TrackedBackgroundTask], session: Option<&str>, id: &str) -> Option<usize> {
    let mut same_id = jobs_with_id(background, id);
    if session.is_some() {
        return same_id.find(|(_, t)| t.session() == session).map(|(at, _)| at);
    }
    let (at, job) = same_id.next()?;
    // An unscoped report can only speak for an unscoped job with no competitor.
    (job.session().is_none() && same_id.next().is_none()).then_some(at)
}

fn ended_job(background: &[TrackedBackgroundTask], session: Option<&str>, id: &str) -> Option<usize> {
    reported_job(background, session, id).or_else(|| {
        let session = session?;
        let mut same_id = jobs_with_id(background, id);
        let (at, job) = same_id.next()?;
        (job.origin == BackgroundOrigin::Legacy
            && same_id.next().is_none()
            && !job.completed_sessions.contains(session))
        .then_some(at)
    })
}

/// Whether reported work holds a thread's task: anything but a command, or more commands than `serving`, those of its
/// agent's commands that left a server listening. A server left listening is meant to stay, as one left detached is
/// ([`left_detached`](super::background_work)); any command beyond those is still at work (a build, a test run beside
/// a dev server).
fn awaited(background: &[TrackedBackgroundTask], serving: usize) -> bool {
    background.iter().any(|t| t.task.kind != BackgroundKind::Shell) || background.len() > serving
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
    use super::*;

    fn shell(id: &str) -> TrackedBackgroundTask {
        let task = BackgroundTask {
            id: id.into(),
            kind: BackgroundKind::Shell,
            name: id.into(),
            activity: None,
            started_at: 0,
        };
        TrackedBackgroundTask::new(task, BackgroundOrigin::Unscoped)
    }

    #[test]
    fn a_command_beside_a_listening_server_still_holds_the_task() {
        assert!(awaited(&[shell("npm run dev"), shell("npm test")], 1), "the test run is still at work");
        assert!(!awaited(&[shell("npm run dev")], 1), "the server alone is meant to stay");
        assert!(awaited(&[shell("npm test")], 0));
        assert!(!awaited(&[], 0));
        let mut workflow = shell("review");
        workflow.task.kind = BackgroundKind::Workflow;
        assert!(awaited(&[shell("npm run dev"), workflow], 1));
    }

    /// A held turn leaves work running; a free turn comes and goes before the agent begins one of its own about that
    /// work, also on the next host: the agent's is held as the one that started the work was.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_the_agent_begins_itself_is_held_as_the_turn_that_left_its_work() {
        use super::super::test_support::{SID, turbo_cfg, turbo_test_actor};
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-own-turn-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("thread-own", &dir, Some("owner"), false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let id = actor.cfg.id.clone();
        let own_turn_at = |actor: &mut Actor| {
            actor.turn = None;
            actor.turn_carried = None;
            actor.hold_turn();
            assert!(!hub.ceilings.holds(&id), "the turn between is free");
            assert!(actor.agent_turn_began("own".into(), Some(SID)));
            hub.ceilings.held(&id).carried
        };
        hub.set_runtime(&id, |r| r.background = vec![shell("build")]);
        actor.turn_carried = Some(Hold::message(Access::Ask));
        actor.hold_turn();
        actor.keep_background_hold();
        assert_eq!(own_turn_at(actor), Access::Ask);
        // Nothing runs any more as it ends: the next one starts from nothing.
        hub.set_runtime(&id, |r| r.background.clear());
        actor.agent_turn = None;
        actor.keep_background_hold();
        assert_eq!(own_turn_at(actor), Access::Allow);
        assert!(actor.network.asks(), "a card can ask about a domain in the agent's own turn too");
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

    #[cfg(unix)]
    mod lifecycle {
        use super::*;
        use crate::agent::bot::Cmd;
        use crate::agent::bot::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::{bot, hub};
        use codync_agent::acp::Incoming;
        use codync_agent::events::Update;
        use codync_network::Access;
        use serde_json::Value;
        use std::path::PathBuf;
        use tokio::sync::mpsc;

        const OWNER: &str = "owner";
        const THREAD: &str = "thread-report";
        const WORKFLOW_REPORT_RECOVERED: &str = "thread_background_workflow_report_recovered";

        async fn thread() -> (TurboFixture, PathBuf, mpsc::UnboundedReceiver<Cmd>) {
            crate::agent::init_runtime();
            let dir = std::env::temp_dir().join(format!("codync-report-{}", uuid::Uuid::new_v4()));
            let hub = hub();
            hub.store.save_bot(&bot(OWNER, "Owner", "/tmp")).unwrap();
            let mut cfg = turbo_cfg(THREAD, &dir, Some(OWNER), false);
            cfg.mode = None;
            cfg.plain = true;
            hub.store.save_bot(&cfg).unwrap();
            work::put_working_for_test(&hub.store, OWNER, THREAD);
            let mut fixture = turbo_test_actor(hub, cfg, &dir, Access::Allow, Some(false)).await;
            let actor = &mut fixture.actor;
            let conn = actor.conn.as_mut().unwrap();
            conn.loaded.insert(SID.into(), Instant::now());
            conn.sessions.tasks = true;
            let rx = actor.hub.attach_bot_for_test(THREAD);
            (fixture, dir, rx)
        }

        fn row(actor: &Actor, id: &str) -> Value {
            let owner = actor.hub.store.bot(OWNER).unwrap().unwrap().config;
            work::wire(&actor.hub, &owner).as_array().unwrap().iter().find(|row| row["id"] == id).unwrap().clone()
        }

        fn report_requests(actor: &Actor) -> usize {
            actor
                .hub
                .store
                .history(THREAD, i64::MAX, 20)
                .unwrap()
                .iter()
                .filter(|e| {
                    e.data["from"] == "host"
                        && e.data["text"].as_str().is_some_and(|t| t.contains("waiting for your report"))
                })
                .count()
        }

        async fn update(actor: &mut Actor, session: &str, event: Value) {
            let update = Update::parse(&json!({"sessionId": session, "update": event}));
            actor.on_incoming(Some(Incoming::Update(update))).await;
        }

        async fn started(actor: &mut Actor, session: &str, id: &str, kind: &str) {
            update(
                actor,
                session,
                json!({
                    "sessionUpdate": "async_task_spawned", "asyncTaskId": id, "taskType": kind, "name": id,
                }),
            )
            .await;
        }

        async fn ended(actor: &mut Actor, session: &str, id: &str, state: &str) {
            update(
                actor,
                session,
                json!({
                    "sessionUpdate": "async_task_state_update", "asyncTaskId": id, "state": state,
                }),
            )
            .await;
        }

        async fn text(actor: &mut Actor, session: &str, words: &str) {
            update(
                actor,
                session,
                json!({
                    "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": words},
                }),
            )
            .await;
        }

        fn begin_primary(actor: &mut Actor) {
            actor.begin_task_source();
            actor.turn = Some(1);
            actor.hub.set_runtime(THREAD, |rt| rt.status = BotStatus::Working);
        }

        async fn finish_primary(actor: &mut Actor, words: &str) {
            let session = actor.turn_session.clone().expect("the primary turn has a session");
            text(actor, &session, words).await;
            actor.turn_ended(Ok(json!({"stopReason": "end_turn"})), &mpsc::unbounded_channel().0).await;
            work::dispatch(&actor.hub, OWNER);
        }

        async fn waits_after_background_turn(actor: &mut Actor) {
            begin_primary(actor);
            started(actor, SID, "build", "workflow").await;
            finish_primary(actor, "Build started.").await;
            assert_eq!(row(actor, "i1")["phase"], "background");
        }

        #[tokio::test]
        async fn the_dispatcher_keeps_a_sibling_reply_until_the_last_one_ends() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            begin_primary(actor);
            actor.turn_session = Some("workflow".into());
            started(actor, SID, "reply", "turn").await;
            started(actor, "sibling-b", "reply", "turn").await;
            finish_primary(actor, "The primary result.").await;
            assert_eq!(row(actor, "i1")["result"], "The primary result.");
            assert!(actor.hub.has_actor(THREAD), "dispatch must not shut down the sibling replies");
            assert!(matches!(rx.try_recv(), Ok(Cmd::TaskOver)));

            started(actor, SID, "reply", "turn").await;
            assert!(actor.turn.is_none(), "a repeated sibling start between turns cannot become an own turn");
            ended(actor, SID, "reply", "failed").await;
            assert!(actor.hub.has_actor(THREAD), "one sibling is still replying");
            assert!(actor.joined_failure.is_none());
            ended(actor, "sibling-b", "reply", "completed").await;
            assert!(!actor.hub.has_actor(THREAD), "ordinary cleanup after the last independent reply");
            assert!(matches!(rx.try_recv(), Ok(Cmd::Shutdown)));
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn the_dispatcher_still_stops_an_empty_thread_without_a_sibling_reply() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            begin_primary(actor);
            finish_primary(actor, "The result.").await;
            assert!(!actor.hub.has_actor(THREAD));
            assert!(matches!(rx.try_recv(), Ok(Cmd::TaskOver)));
            assert!(matches!(rx.try_recv(), Ok(Cmd::Shutdown)));
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn the_dispatcher_hands_following_work_to_a_thread_with_a_sibling_reply() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            let key = format!("work.{OWNER}");
            let mut tasks: Value = serde_json::from_str(&actor.hub.store.kv_get(&key).unwrap()).unwrap();
            tasks.as_array_mut().unwrap().push(json!({
                "id": "next", "title": "Follow the first task", "brief": "Do the next task", "order": 2,
                "status": "waiting", "after": "i1", "createdAt": 2,
            }));
            actor.hub.store.kv_set(&key, &tasks.to_string()).unwrap();
            begin_primary(actor);
            started(actor, "sibling", "reply", "turn").await;
            finish_primary(actor, "The first result.").await;
            assert_eq!(row(actor, "next")["thread"], THREAD);
            ended(actor, "sibling", "reply", "failed").await;
            assert_eq!(row(actor, "next")["status"], "working");
            assert!(matches!(rx.try_recv(), Ok(Cmd::TaskOver)));
            assert!(matches!(rx.try_recv(), Ok(Cmd::Send { .. })));
            assert!(rx.try_recv().is_err(), "no shutdown or sibling-generated prompt");
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn a_deferred_report_runs_once_with_its_result_after_the_last_independent_reply() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            begin_primary(actor);
            started(actor, "sibling", "reply", "turn").await;
            started(actor, SID, "build", "workflow").await;
            started(actor, "sibling", "build", "workflow").await;
            finish_primary(actor, "Build started.").await;
            ended(actor, SID, "build", "completed").await;
            assert_eq!(actor.hub.runtime(THREAD).background.len(), 1);
            assert!(actor.hub.runtime(THREAD).pending_report.is_none());
            ended(actor, "sibling", "build", "stopped").await;
            actor.tend_own_turn().await;
            assert_eq!(report_requests(actor), 0);
            assert_eq!(row(actor, "i1")["status"], "working");
            assert!(actor.turn.is_none(), "the sibling hasn't joined the work");
            ended(actor, "sibling", "reply", "failed").await;
            actor.tend_own_turn().await;
            ended(actor, SID, "build", "stopped").await;
            actor.tend_own_turn().await;
            assert_eq!(report_requests(actor), 1);
            assert_eq!(row(actor, "i1")["phase"], "settling");
            assert_eq!(row(actor, "i1")["status"], "working", "only the real report ends the task");

            let (done_tx, mut done_rx) = mpsc::unbounded_channel();
            let report = rx.try_recv().expect("the normal scheduler posted a prompt");
            assert!(matches!(report, Cmd::Send { .. }));
            assert!(actor.on_cmd(report, &done_tx).await);
            let done = tokio::time::timeout(Duration::from_secs(5), done_rx.recv()).await.unwrap().unwrap();
            actor.turn_ended(done, &done_tx).await;
            assert_eq!(row(actor, "i1")["result"], "Build started.\n\ndone");
            assert_eq!(row(actor, "i1")["status"], "done");
            assert_eq!(report_requests(actor), 1);
            let events = actor.hub.analytics.take_events();
            let count = |name: &str, key: &str, value: &str| {
                events.iter().filter(|event| event["event"] == name && event["properties"][key] == value).count()
            };
            assert_eq!(count("thread_background", "outcome", "stopped"), 1);
            assert_eq!(count("thread_settled", "action", "asked"), 1);
            assert_eq!(count("thread_settled", "action", "reported"), 1);
            assert!(events.iter().all(|event| event["event"] != WORKFLOW_REPORT_RECOVERED));
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        fn track_detached_build(actor: &mut Actor, expired: bool) {
            actor.conn.as_mut().unwrap().sessions.tasks = false;
            actor.note_left_detached("build".into());
            if expired {
                actor.hub.set_runtime(THREAD, |rt| rt.background[0].task.started_at = 1);
            }
            actor.detached_checked = Instant::now().checked_sub(Duration::from_mins(1)).unwrap();
        }

        async fn detach_during_sibling_reply(actor: &mut Actor, expired: bool) {
            track_detached_build(actor, expired);
            started(actor, "sibling", "reply", "turn").await;
            assert!(actor.turn.is_none(), "the automatic reply belongs to a different session");
            actor.tend_detached().await;
            assert_eq!(actor.hub.runtime(THREAD).background, Vec::<TrackedBackgroundTask>::new());
            assert_eq!(report_requests(actor), 0, "the sibling is still replying");
        }

        #[track_caller]
        fn assert_detached_completion_event(actor: &Actor, deferred: bool, outcome: &str) {
            const DEFERRED: &str = "report_deferred_by_independent_reply";
            let events = actor.hub.analytics.take_events();
            let mut completions = events
                .iter()
                .filter(|event| event["event"] == "thread_background" && event["properties"]["outcome"] == outcome);
            let completed = completions.next().expect("the detached work completed");
            assert_eq!(completed["properties"]["kind"], "other");
            assert_eq!(completed["properties"].get(DEFERRED), deferred.then_some(&Value::Bool(true)));
            assert!(completions.next().is_none(), "later ticks must not count the completion again");
            assert_eq!(
                events.iter().filter(|event| event["properties"].get(DEFERRED).is_some()).count(),
                usize::from(deferred)
            );
        }

        #[tokio::test]
        async fn detached_completion_or_expiration_reports_once_after_the_independent_reply() {
            for expired in [false, true] {
                let (mut fixture, dir, mut rx) = thread().await;
                let actor = &mut fixture.actor;
                detach_during_sibling_reply(actor, expired).await;
                assert_eq!(
                    actor.hub.runtime(THREAD).pending_report.map(|report| report.why),
                    Some(SettleWhy::DetachedEnded)
                );
                assert_eq!(row(actor, "i1")["phase"], "background");

                actor.detached_checked = Instant::now().checked_sub(Duration::from_mins(1)).unwrap();
                actor.tend_detached().await;
                ended(actor, SID, "reply", "completed").await;
                actor.tend_own_turn().await;
                assert_eq!(report_requests(actor), 0, "an end in the wrong session does not release the report");
                ended(actor, "sibling", "reply", "completed").await;
                actor.tend_own_turn().await;
                actor.tend_own_turn().await;
                assert_eq!(report_requests(actor), 1);
                assert_eq!(row(actor, "i1")["phase"], "settling");
                assert!(actor.hub.runtime(THREAD).pending_report.is_none());

                let (done_tx, mut done_rx) = mpsc::unbounded_channel();
                let report = rx.try_recv().expect("the scheduler sent the detached work report request");
                assert!(matches!(report, Cmd::Send { .. }));
                assert!(actor.on_cmd(report, &done_tx).await);
                let done = tokio::time::timeout(Duration::from_secs(5), done_rx.recv()).await.unwrap().unwrap();
                actor.turn_ended(done, &done_tx).await;
                assert_eq!(row(actor, "i1")["result"], "done");
                assert_eq!(row(actor, "i1")["status"], "done");
                assert_eq!(report_requests(actor), 1);
                assert_detached_completion_event(actor, true, if expired { "gave_up" } else { "completed" });
                actor.kill_agent().await;
                std::fs::remove_dir_all(dir).unwrap();
            }
        }

        #[tokio::test]
        async fn detached_completion_without_an_independent_reply_is_not_counted_as_deferred() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            track_detached_build(actor, false);
            actor.tend_detached().await;
            assert_eq!(report_requests(actor), 1);
            assert!(matches!(rx.try_recv(), Ok(Cmd::Send { .. })));
            assert_detached_completion_event(actor, false, "completed");
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn a_saved_waiting_message_takes_priority_over_a_detached_report() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            actor
                .hub
                .store
                .insert_entry(
                    &Lane::main(THREAD),
                    crate::store::EntryKind::User,
                    1,
                    &json!({ "text": "I have another question", "status": "queued" }),
                )
                .unwrap();
            assert!(actor.queue.is_empty(), "the actor has not received the saved message");
            detach_during_sibling_reply(actor, false).await;
            assert_detached_completion_event(actor, false, "completed");

            ended(actor, "sibling", "reply", "completed").await;
            actor.tend_own_turn().await;
            assert_eq!(report_requests(actor), 0);
            assert!(rx.try_recv().is_err());
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn a_deferred_detached_report_does_not_follow_a_replacement_task_or_attempt() {
            for (field, value, id) in [("id", json!("replacement"), "replacement"), ("startedAt", json!(2), "i1")] {
                let (mut fixture, dir, mut rx) = thread().await;
                let actor = &mut fixture.actor;
                detach_during_sibling_reply(actor, true).await;
                assert!(actor.hub.runtime(THREAD).pending_report.is_some());

                actor.hub.set_runtime(THREAD, |rt| rt.status = BotStatus::NeedsYou);
                ended(actor, "sibling", "reply", "completed").await;
                actor.tend_own_turn().await;
                assert!(actor.hub.runtime(THREAD).pending_report.is_some(), "the user's answer comes first");
                assert_eq!(report_requests(actor), 0);

                let key = format!("work.{OWNER}");
                let mut tasks: Value = serde_json::from_str(&actor.hub.store.kv_get(&key).unwrap()).unwrap();
                tasks[0][field] = value;
                actor.hub.store.kv_set_json(&key, &tasks).unwrap();
                actor.hub.set_runtime(THREAD, |rt| rt.status = BotStatus::Idle);
                actor.tend_own_turn().await;
                assert!(actor.hub.runtime(THREAD).pending_report.is_none());
                assert_eq!(report_requests(actor), 0);
                assert_eq!(row(actor, id)["status"], "working");
                assert!(rx.try_recv().is_err());
                actor.kill_agent().await;
                std::fs::remove_dir_all(dir).unwrap();
            }
        }

        #[tokio::test]
        async fn detached_completion_keeps_the_same_attempts_report_but_replaces_a_stale_one() {
            for stale in [false, true] {
                let (mut fixture, dir, _) = thread().await;
                let actor = &mut fixture.actor;
                let pending =
                    work::pending_report(&actor.hub, &actor.cfg, SettleWhy::BackgroundEnded, Instant::now(), false)
                        .unwrap();
                actor.hub.set_runtime(THREAD, |rt| rt.pending_report = Some(pending.clone()));
                if stale {
                    let key = format!("work.{OWNER}");
                    let mut tasks: Value = serde_json::from_str(&actor.hub.store.kv_get(&key).unwrap()).unwrap();
                    tasks[0]["startedAt"] = 2.into();
                    actor.hub.store.kv_set_json(&key, &tasks).unwrap();
                }
                detach_during_sibling_reply(actor, true).await;
                let kept = actor.hub.runtime(THREAD).pending_report.unwrap();
                if stale {
                    assert_eq!(kept.why, SettleWhy::DetachedEnded);
                } else {
                    assert_eq!(kept, pending);
                }
                ended(actor, "sibling", "reply", "completed").await;
                actor.tend_own_turn().await;
                assert_eq!(report_requests(actor), 1);
                assert_detached_completion_event(actor, stale, "gave_up");
                actor.kill_agent().await;
                std::fs::remove_dir_all(dir).unwrap();
            }
        }

        #[tokio::test]
        async fn a_report_waits_for_a_separate_workflow_reopen_failure_to_clear_the_turn() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            waits_after_background_turn(actor).await;

            begin_primary(actor);
            actor.active_workflow = Some("separate-step".into());
            actor.turn_session = None;
            ended(actor, SID, "build", "stopped").await;
            assert_eq!(actor.hub.runtime(THREAD).background, Vec::<TrackedBackgroundTask>::new());
            assert_eq!(
                actor.hub.runtime(THREAD).pending_report.map(|report| report.why),
                Some(SettleWhy::BackgroundStopped)
            );
            actor.tend_own_turn().await;
            assert_eq!(report_requests(actor), 0, "the workflow still holds the turn");
            assert!(rx.try_recv().is_err());

            actor.start_failed(&anyhow::anyhow!("workflow reopen setup failed"));
            actor.active_workflow = None;
            assert!(actor.turn.is_none());
            assert_eq!(row(actor, "i1")["status"], "working");
            assert_eq!(report_requests(actor), 0, "the next scheduler tick sends the report request");

            actor.tend_own_turn().await;
            ended(actor, SID, "build", "stopped").await;
            actor.tend_own_turn().await;
            assert_eq!(row(actor, "i1")["phase"], "settling");
            assert_eq!(report_requests(actor), 1);
            assert!(matches!(rx.try_recv(), Ok(Cmd::Send { .. })));
            assert!(rx.try_recv().is_err(), "no duplicate request");
            let events = actor.hub.analytics.take_events();
            let mut reports = events.iter().filter(|event| {
                event["event"] == WORKFLOW_REPORT_RECOVERED
                    || event["event"] == "thread_settled" && event["properties"]["action"] == "asked"
            });
            assert_eq!(reports.next().expect("the report was asked for")["event"], "thread_settled");
            let event = reports.next().expect("the workflow recovery was counted");
            assert_eq!(event["event"], WORKFLOW_REPORT_RECOVERED);
            analytics::assert_event_properties(event, &json!({}));
            assert!(reports.next().is_none());
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn the_task_turn_itself_reports_when_its_last_job_ends_mid_turn() {
            let (mut fixture, dir, _) = thread().await;
            let actor = &mut fixture.actor;
            begin_primary(actor);
            started(actor, SID, "build", "workflow").await;
            ended(actor, SID, "build", "stopped").await;
            assert!(actor.hub.runtime(THREAD).pending_report.is_none());
            finish_primary(actor, "The build stopped.").await;
            assert_eq!(row(actor, "i1")["result"], "The build stopped.");
            assert_eq!(report_requests(actor), 0);
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn a_lost_reported_job_does_not_ask_a_replacement_round_for_the_previous_report() {
            let (mut fixture, dir, _) = thread().await;
            let actor = &mut fixture.actor;
            waits_after_background_turn(actor).await;
            started(actor, "sibling", "reply", "turn").await;
            ended(actor, SID, "build", "lost").await;
            assert_eq!(report_requests(actor), 0);
            let key = format!("work.{OWNER}");
            let mut tasks: Value = serde_json::from_str(&actor.hub.store.kv_get(&key).unwrap()).unwrap();
            tasks[0]["startedAt"] = 2.into();
            actor.hub.store.kv_set(&key, &tasks.to_string()).unwrap();
            ended(actor, "sibling", "reply", "completed").await;
            actor.tend_own_turn().await;
            assert_eq!(report_requests(actor), 0);
            assert_eq!(row(actor, "i1")["status"], "working");
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn a_stale_workflow_deferred_report_is_not_asked_for_or_counted() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            waits_after_background_turn(actor).await;
            begin_primary(actor);
            actor.active_workflow = Some("separate-step".into());
            actor.turn_session = None;
            ended(actor, SID, "build", "lost").await;
            assert_eq!(report_requests(actor), 0);
            assert!(actor.hub.runtime(THREAD).pending_report.is_some());
            let key = format!("work.{OWNER}");
            let mut tasks: Value = serde_json::from_str(&actor.hub.store.kv_get(&key).unwrap()).unwrap();
            tasks[0]["startedAt"] = 2.into();
            actor.hub.store.kv_set(&key, &tasks.to_string()).unwrap();
            actor.start_failed(&anyhow::anyhow!("workflow reopen setup failed"));
            actor.active_workflow = None;
            actor.tend_own_turn().await;
            assert_eq!(report_requests(actor), 0);
            assert!(rx.try_recv().is_err());
            assert_eq!(row(actor, "i1")["status"], "working");
            assert!(actor.hub.runtime(THREAD).pending_report.is_none());
            assert!(actor.hub.analytics.take_events().iter().all(|event| event["event"] != WORKFLOW_REPORT_RECOVERED));
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[tokio::test]
        async fn a_matching_own_reply_takes_the_report_and_keeps_its_failure() {
            let (mut fixture, dir, mut rx) = thread().await;
            let actor = &mut fixture.actor;
            let (done_tx, mut done_rx) = mpsc::unbounded_channel();
            actor.done_tx = Some(done_tx.clone());
            waits_after_background_turn(actor).await;
            started(actor, "sibling", "reply", "turn").await;
            ended(actor, SID, "build", "completed").await;
            started(actor, SID, "reply", "turn").await;
            ended(actor, "sibling", "reply", "completed").await;
            assert!(done_rx.try_recv().is_err(), "the sibling end cannot finish the matching own turn");
            ended(actor, SID, "reply", "failed").await;
            let done = done_rx.try_recv().expect("the matching own turn has ended");
            assert!(done.is_err());
            actor.turn_ended(done, &done_tx).await;
            work::dispatch(&actor.hub, OWNER);
            actor.tend_own_turn().await;
            assert_eq!(row(actor, "i1")["status"], "failed");
            assert_eq!(report_requests(actor), 0);
            assert!(matches!(rx.try_recv(), Ok(Cmd::TaskOver)));
            assert!(matches!(rx.try_recv(), Ok(Cmd::Shutdown)));
            actor.kill_agent().await;
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
