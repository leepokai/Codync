//! What a thread's agent reports running apart from its turn ([`Event::Task`], `Background::Reported`): a command
//! or a workflow it started in the background, a monitor. Its task waits on that work between turns, the list shows
//! in the thread, and the turn the agent begins by itself once such work ends is a turn of the thread's, whose last
//! message is the task's report when nothing else still runs.

use super::{Actor, Done};
use crate::analytics::{self, Event as Analytics};
use crate::chat::work::{self, SettleWhy};
use crate::hub::{BackgroundKind, BackgroundTask, BotStatus};
use codync_agent::acp::RpcError;
use codync_agent::events::{Task, TaskChange, TaskEnd, TaskKind};
use serde_json::json;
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
    Own(String),
    /// A turn of the thread ran: that turn goes on with it, and ends once both have (`turn_ended`).
    Joined(String),
}

impl AgentTurn {
    fn id(&self) -> &str {
        match self {
            Self::Own(id) | Self::Joined(id) => id,
        }
    }
}

impl Actor {
    /// A report about the agent's background work, from session `session`.
    pub(super) async fn on_task(&mut self, task: Task, session: Option<&str>) {
        let failure = task.failure();
        let Task { id, change, .. } = task;
        match change {
            TaskChange::Started { kind: TaskKind::Turn, .. } => self.agent_turn_began(id, session),
            TaskChange::Started { kind, name, description, .. } => {
                let kind = kind_of(kind);
                let activity = description.filter(|d| *d != name);
                let task = BackgroundTask { id, kind, name, activity, started_at: crate::store::now_ms() };
                self.capture(kind, "started");
                self.hub.set_runtime(&self.cfg.id, |r| r.background.push(task));
            }
            TaskChange::Progress { activity: Some(activity) } => self.hub.set_runtime(&self.cfg.id, |r| {
                if let Some(task) = r.background.iter_mut().find(|t| t.id == id) {
                    task.activity = Some(activity);
                }
            }),
            TaskChange::Ended(end) if self.agent_turn.as_ref().is_some_and(|t| t.id() == id) => {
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
        self.idle_from_now();
        if self.turn.is_some() || self.awaits_background().await {
            return;
        }
        // The agent hears nothing of a stop, or of work it lost track of, so no turn of its own follows: the thread is
        // asked for its report now. Otherwise the agent begins a turn by itself about what the work said, whose end is
        // the report; if it doesn't within `own_turn_wait`, the host asks (`tend_background`).
        if matches!(end, TaskEnd::Stopped | TaskEnd::Lost) && !self.held() {
            work::settle(&self.hub, &self.cfg, SettleWhy::BackgroundStopped);
        } else {
            self.own_turn_due = Some(Instant::now() + own_turn_wait());
        }
    }

    /// On the actor's tick, for a thread between turns: the agent never began its own turn after its background work
    /// ended, so nothing runs any more and the thread is asked for its report (`work::settle`), once it waits on no one.
    /// While it still seems to (a server's command read as a command it waits on, when what listens couldn't be read),
    /// the wait starts again rather than leaving the task working with no one left to settle it.
    pub(super) async fn tend_own_turn(&mut self) {
        if !self.cfg.is_thread() || self.turn.is_some() || self.held() {
            return;
        }
        if self.own_turn_due.is_some_and(|due| Instant::now() >= due) {
            if self.awaits_background().await {
                self.own_turn_due = Some(Instant::now() + own_turn_wait());
            } else {
                self.own_turn_due = None;
                work::settle(&self.hub, &self.cfg, SettleWhy::BackgroundEnded);
            }
        }
    }

    /// The agent began a turn by itself (to answer what its background work said as it ended): while no turn of the
    /// thread runs, it is one, so what it does shows and asks as a turn's does, and its end ends it as one.
    fn agent_turn_began(&mut self, id: String, session: Option<&str>) {
        if self.conn.is_none() || !self.cfg.is_thread() {
            return;
        }
        self.own_turn_due = None;
        if self.turn.is_some() {
            self.agent_turn = Some(AgentTurn::Joined(id));
            return;
        }
        // A side session's own turn is held as all its turns are, to the rules as they are now.
        self.hold_side();
        self.own_turn_unheld = self.hub.ceilings.holds(&self.cfg.id);
        self.side_turn_began("self", self.hub.ceilings.held(&self.cfg.id));
        let turn = self.hub.store.max_turn(&self.lane.chat) + 1;
        self.turn = Some(turn);
        self.agent_turn = Some(AgentTurn::Own(id));
        if let Some(session) = session {
            self.turn_session = Some(session.to_owned());
        }
        self.turn_text = None;
        self.turn_entries.clear();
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
        let properties = json!({"agent": self.cfg.backend, "afterEnd": ended_by.is_some(), "endedBy": ended_by});
        analytics::capture(&self.hub, Analytics::ThreadAgentTurn, properties.as_object().cloned().unwrap_or_default());
    }

    /// The turn the agent began by itself ended: the thread's turn ends as a prompt's does (`turn_ended`), with how
    /// the prompt it joined ended, if it did. A stop the user asked for still reads as one there (`stop_requested`).
    fn agent_turn_ended(&mut self, end: TaskEnd, failure: Option<RpcError>) {
        self.end_agent_turn(match end {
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
        });
    }

    /// No prompt answers a turn the agent began by itself, so it ends here, with `own`: one it began with no turn of
    /// the thread's running; one it joined ends as the prompt did, once that has (still none while the prompt runs),
    /// failed when it failed (`joined_failure`).
    fn end_agent_turn(&mut self, own: Done) {
        let done = match self.agent_turn.take() {
            Some(AgentTurn::Own(_)) => Some(own),
            Some(AgentTurn::Joined(_)) => {
                if let Err(error) = own {
                    self.joined_failure.get_or_insert(error);
                }
                self.held_done.take()
            }
            None => None,
        };
        if let (Some(done), Some(done_tx)) = (done, &self.done_tx) {
            let _ = done_tx.send(done);
        }
    }

    /// The agent stopped (or crashed): the work it ran in the background is gone with it, and so is a turn it began
    /// by itself. Between turns, the task that waited on that work fails.
    pub(super) fn background_lost(&mut self) {
        self.end_agent_turn(Err(anyhow::anyhow!("its agent stopped")));
        if self.hub.runtime(&self.cfg.id).background.is_empty() {
            return;
        }
        self.hub.set_runtime(&self.cfg.id, |r| r.background.clear());
        if self.turn.is_none() {
            let why = "its agent stopped while its background work still ran".to_owned();
            self.turn_over(work::Outcome::Failed(work::Failure::Agent, why));
        }
    }

    /// The agent's own turn on a held side session: its live session takes the hold now, as a queued turn's does before
    /// it starts, since the mode it was left in may approve tools by itself. A Turbo process can't be lowered: it is
    /// retired, which ends the turn; a session that doesn't switch in time is stopped.
    pub(super) async fn hold_own_turn(&mut self) {
        if !std::mem::take(&mut self.own_turn_unheld) || !matches!(self.agent_turn, Some(AgentTurn::Own(_))) {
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
        let properties = json!({"agent": self.cfg.backend, "kind": kind, "outcome": outcome});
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
    use super::*;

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
