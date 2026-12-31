//! A Stop holds until the user, or a task, writes to the bot again. An agent that goes on towards a goal by itself
//! (`background_tasks`, `untold_turns`) runs nothing between two rounds that a cancel could end, and may begin the next
//! while one is on its way to it. So the Stop is kept, and a round that begins after it is stopped as it begins, whether
//! the user pressed it in a round or between two.
//!
//! The turn it stops may take up to [`CANCEL_GRACE`] to end (#1792). What its agent still says, asks for or calls until
//! then goes nowhere, and what came of the bot's work begins no turn after it.

use super::background_tasks::{Begun, OwnTurn};
use super::{Actor, CANCEL_GRACE};
use crate::analytics::{self, Event as Analytics, Outlived};
use crate::chat::team::conclusion;
use crate::hub::Hub;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long after a Stop a turn goes on with what it stopped, of an agent that doesn't say what its turns are about:
/// longer than Kilo waits between rounds.
const AFTER_STOP: Duration = Duration::from_secs(10);

/// What an agent is told that calls one of Codync's tools in a turn that was told to end.
pub(super) const TOO_LATE: &str = "this turn was stopped: nothing it calls is done any more. End it now.";

/// The agent of `chat` (a bot's, a thread's or its side chat's) calls one of Codync's tools: refused in a turn that was
/// told to end.
pub fn refuse_late_call(hub: &Hub, chat: &str) -> Result<()> {
    let runtime = hub.runtime(chat);
    if !runtime.turn_stopping() {
        return Ok(());
    }
    let row = hub.store.bot(crate::store::group_chat_member(chat).unwrap_or(chat)).ok().flatten();
    let agent = row.map(|row| runtime.agent(&row.config).to_owned()).unwrap_or_default();
    analytics::stop_outlived(hub, &agent, Outlived::Tool);
    bail!(TOO_LATE)
}

/// The user's last Stop, while it holds.
pub(super) struct HeldStop {
    /// The session whose agent it stops.
    session: String,
    at: Instant,
    /// No turn ran as the user pressed it.
    between: bool,
    /// The chat says that the bot stopped.
    said: bool,
    /// The rounds its agent was stopped in as they began, since it or the host's last prompt.
    rounds: u32,
    /// Its agent still said something in the turn it stopped.
    spoke: bool,
}

impl Actor {
    /// The user stops what the bot does, and what its agent would go on with by itself.
    pub(super) fn hold_stop(&mut self) {
        self.count_lost_stop();
        let between = self.turn.is_none();
        let session = if between { &self.session_id } else { &self.turn_session };
        self.held_stop = session.clone().map(|session| HeldStop {
            session,
            at: Instant::now(),
            between,
            said: false,
            rounds: 0,
            spoke: false,
        });
    }

    /// Whether `what` comes from the agent of a turn that was told to end, so it goes nowhere.
    pub(super) fn comes_late(&mut self, what: Outlived) -> bool {
        if self.turn.is_none() || !self.is_stopped() {
            return false;
        }
        // Words come in many pieces: they count once.
        let counted = what == Outlived::Words
            && self.held_stop.as_mut().is_some_and(|stop| std::mem::replace(&mut stop.spoke, true));
        if !counted {
            analytics::stop_outlived(&self.hub, &self.cfg.backend, what);
        }
        true
    }

    /// The user stopped this chat: what came of the bot's talks and work and waits to be read begins no turn by itself.
    pub(super) fn stop_records(&self) {
        if !self.cfg.in_box() && conclusion::stopped(&self.hub, &self.cfg.id) {
            analytics::stop_outlived(&self.hub, &self.cfg.backend, Outlived::Report);
        }
    }

    /// A prompt goes out in the turn's session. One the user or a task wrote (`asked`) lifts the last Stop there. One of
    /// the host's own doesn't, though its agent may take the goal up again with it.
    pub(super) fn prompted(&mut self, asked: bool) {
        let Some(stop) = self.turns_held_stop() else { return };
        if asked {
            self.held_stop = None;
        } else {
            stop.rounds = 0;
        }
    }

    /// The user's last Stop, when it holds in the turn's session.
    fn turns_held_stop(&mut self) -> Option<&mut HeldStop> {
        self.held_stop.as_mut().filter(|stop| self.turn_session.as_ref() == Some(&stop.session))
    }

    /// Whether the user's last Stop holds for `own`: a round towards a goal of the session it stopped.
    fn stop_holds_for(&self, own: &OwnTurn) -> bool {
        self.held_stop.as_ref().is_some_and(|stop| {
            let said = !self.own_turns_untold() || self.goes_on_untold();
            own.is_round_in(&stop.session) && (said || stop.at.elapsed() < AFTER_STOP)
        })
    }

    /// The agent began a turn by itself (`own_turn_begins`). A round the user's Stop holds for ends there.
    pub(super) async fn agent_turn_began(&mut self, own: OwnTurn) {
        let held = self.stop_holds_for(&own);
        match self.own_turn_begins(own.clone()).await {
            Begun::Shown if held => {
                self.count_stopped_round();
                self.tend_stop().await;
            }
            Begun::Unshown if held => self.stop_unshown(&own).await,
            Begun::Shown | Begun::Unshown | Begun::Nothing => {}
        }
    }

    /// As a round begins, and on the actor's tick: one the user's Stop holds for ends once it alone holds the chat's
    /// turn. It is told again until it does: its agent began it before it could hear of the Stop, or dropped the cancel
    /// (Qwen Code takes none from when it says that a round begins until that runs).
    pub(super) async fn tend_stop(&mut self) {
        if self.own_turn_alone().is_none_or(|own| !self.stop_holds_for(own)) {
            return;
        }
        if let Some(deadline) = self.cancel_deadline {
            self.cancel_running().await;
            self.stop_unanswered(deadline).await;
        } else if self.held_done.is_some() {
            // It went on in a turn of the host's own, whose answer stays.
            self.wind_down().await;
        } else {
            self.hub.end_turn(&self.cfg.id);
            self.stop_turn().await;
        }
    }

    /// Tells the agent to stop the running turn. One it began by itself goes by its name: it may be over by now, and
    /// Codync's adapters take a cancel that finds nothing running for the next message's.
    pub(super) async fn cancel_running(&self) {
        let (Some(conn), Some(session)) = (&self.conn, &self.turn_session) else { return };
        let session = conn.acp.session(session);
        // Only an agent that exited can't be told, and its turn ends with it.
        let _ = match self.own_turn_alone() {
            Some(own) => session.cancel_own(own.id()).await,
            None => session.cancel().await,
        };
    }

    /// A round began in a session the chat has left since (a new session, a rewind), whose goal the user stopped.
    async fn stop_unshown(&mut self, own: &OwnTurn) {
        let (Some(conn), Some(session)) = (&self.conn, own.session()) else { return };
        if conn.sessions.stop_own_turn_by_closing() {
            self.closes_by(session, Instant::now() + CANCEL_GRACE).await;
        } else if let Err(error) = conn.acp.session(session).cancel_own(own.id()).await {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't stop a round of a session left behind");
        }
    }

    /// Closes `session`, which its agent opens again when it is next needed. Whether it closed by `deadline`: a close can
    /// wait for the agent's tools, so it keeps to the Stop's time, not to the longer one a session request has.
    pub(super) async fn closes_by(&mut self, session: &str, deadline: Instant) -> bool {
        let closed = tokio::time::timeout_at(deadline.into(), self.close_reopenable(session)).await;
        closed.is_ok() && !self.holds(session)
    }

    /// The turn the user stopped is over. The chat says so once for each Stop, however many rounds that ends.
    pub(super) fn say_stopped(&mut self) {
        let said =
            self.stop_requested && self.turns_held_stop().is_some_and(|stop| std::mem::replace(&mut stop.said, true));
        if !said {
            self.stop_notice("Stopped.", "cancelled");
        }
    }

    /// The agent began a round after the Stop and is told to stop in it. One begins where it couldn't hear of the Stop
    /// yet, and a second on Qwen Code, which drops a cancel that comes as a round begins or ends: a third shows that
    /// being told doesn't end its goal.
    fn count_stopped_round(&mut self) {
        let Some(stop) = &mut self.held_stop else { return };
        stop.rounds += 1;
        if stop.rounds == 3 {
            tracing::warn!(bot = %self.cfg.id, "the agent went on by itself after a stop");
            self.capture_stop(Analytics::OwnTurnAfterStop, &json!({"agent": self.cfg.backend}));
        }
    }

    /// The user presses Stop in a turn the agent began by itself right after a Stop pressed between two: that one was
    /// lost.
    fn count_lost_stop(&self) {
        let (Some(stop), Some(own)) = (&self.held_stop, self.own_turn_alone()) else { return };
        if !stop.between || stop.at.elapsed() >= AFTER_STOP || self.cancel_deadline.is_some() {
            return;
        }
        let goal = own.is_round_in(&stop.session);
        tracing::warn!(bot = %self.cfg.id, goal, "a stop between two turns of the agent's own was lost");
        self.capture_stop(Analytics::StopBetweenRoundsLost, &json!({"agent": self.cfg.backend, "goal": goal}));
    }

    fn capture_stop(&self, event: Analytics, properties: &Value) {
        analytics::capture(&self.hub, event, properties.as_object().cloned().unwrap_or_default());
    }
}

// The stand-in agent the actor is built with runs on Unix.
#[cfg(all(test, unix))]
mod tests;
