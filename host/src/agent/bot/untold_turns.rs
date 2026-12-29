//! Turns an agent begins by itself and never says so ([`Capabilities::own_turns_untold`]): Kilo and `DeepSeek` Harness go on
//! towards a goal of the session's with the updates a prompt's turn has, and nothing tells that one began or ended. What
//! only a turn does begins one here, and quiet after a message that closes it ends it; in between it is a turn of the
//! agent's own as any other (`background_tasks`).
//!
//! [`Capabilities::own_turns_untold`]: codync_agent::acp::Capabilities::own_turns_untold

use super::Actor;
use super::background_tasks::{AgentTurn, OwnTurn, Rest};
use super::turn::tool_open;
use crate::analytics::{self, Event as Analytics};
use codync_agent::acp::Incoming;
use codync_agent::acp::own_turns::goal_goes_on;
use codync_agent::events::{Event, ToolCall};
use serde_json::json;
use std::time::{Duration, Instant};

/// How long after its last message such a turn is over: Kilo begins its next round some five seconds after one.
const QUIET: Duration = Duration::from_secs(15);
/// How long after its last word a message is one of its own, not more of the last one.
const APART: Duration = Duration::from_secs(1);
/// How long an agent that said it goes on, or is in the middle of a turn, may say nothing: `DeepSeek` Harness sends a
/// message once it is whole, so a long thought is silent.
const LONGEST_THOUGHT: Duration = Duration::from_mins(10);
/// How long after a stop what still comes is the end of what was stopped.
const TRAILING: Duration = Duration::from_secs(3);
/// How long after a stop a turn the agent begins goes on with what was stopped: longer than Kilo waits between rounds.
const AFTER_STOP: Duration = Duration::from_secs(10);

/// What is known of such an agent between its turns.
#[derive(Default)]
pub(super) struct Untold {
    /// The session whose goal its agent goes on with by itself, as its goal tools said last.
    goal: Option<String>,
    stopped: Option<Instant>,
}

impl Actor {
    fn own_turns_untold(&self) -> bool {
        self.conn.as_ref().is_some_and(|conn| conn.sessions.own_turns_untold())
    }

    /// Whether `inc`, which came with no turn running, shows that the agent began one by itself: it says or does
    /// something, or asks for a permission.
    pub(super) fn begins_untold(&self, inc: &Incoming) -> bool {
        if !self.untold_may_begin() {
            return false;
        }
        let session = match inc {
            Incoming::Update(update) => match &update.event {
                Event::Text { text, .. } if text.trim().is_empty() => return false,
                Event::Text { .. } | Event::Thought { .. } | Event::ToolStarted(_) => update.session.clone(),
                _ => return false,
            },
            Incoming::Request(request) => request.permission().and_then(|asked| asked.session),
            _ => None,
        };
        session == self.session_id
    }

    fn untold_may_begin(&self) -> bool {
        self.turn.is_none()
            && self.in_place.is_none()
            && self.session_id.is_some()
            && self.own_turns_untold()
            && self.untold.stopped.is_none_or(|at| at.elapsed() >= TRAILING)
    }

    pub(super) async fn begin_untold(&mut self) {
        let session = self.session_id.clone();
        self.agent_turn_began(OwnTurn::goal("untold", session.as_deref())).await;
    }

    /// The running turn's agent begins to say something, not recorded yet: in a turn of its own that it doesn't tell of,
    /// a message after a pause begins its next round.
    pub(super) fn untold_says_more(&mut self) {
        if self.own_turn_rest.is_some() && self.heard.elapsed() >= APART && self.own_turns_untold() {
            self.part_text();
        }
    }

    /// The running turn's agent said or did something, handled by now: in a turn of its own that it doesn't tell of, a
    /// message or a refused call (`closes`) with no call running may be its last.
    pub(super) fn untold_went_on(&mut self, closes: bool) {
        if !matches!(self.agent_turn, Some(AgentTurn::Own(_))) || !self.own_turns_untold() {
            return;
        }
        let wait = if self.untold.goal.is_some() { LONGEST_THOUGHT } else { QUIET };
        self.own_turn_rest =
            (closes && !self.calls_run()).then(|| Rest::new(wait, Ok(json!({"stopReason": "end_turn"}))));
    }

    /// A tool call of the running turn, which may say how the session's goal stands.
    pub(super) fn hear_of_goal(&mut self, call: &ToolCall) {
        if self.own_turns_untold()
            && let Some(goes_on) = goal_goes_on(call)
        {
            self.untold.goal = self.turn_session.clone().filter(|_| goes_on);
        }
    }

    /// On the actor's tick: a goal the agent goes on with is its turn before it says a word, and one that went quiet
    /// for longer than any thought takes is over.
    pub(super) async fn tend_untold(&mut self) {
        let goes_on = self.untold.goal.is_some() && self.untold.goal == self.session_id;
        if goes_on && self.queue.is_empty() && self.untold_may_begin() {
            return self.begin_untold().await;
        }
        if matches!(self.agent_turn, Some(AgentTurn::Own(_)))
            && self.own_turns_untold()
            && self.heard.elapsed() >= LONGEST_THOUGHT
            && !self.calls_run()
        {
            self.untold.goal = None;
            self.end_agent_turn(Ok(json!({"stopReason": "end_turn"})));
        }
    }

    /// The running turn was told to stop. No agent answers for a turn of its own that it doesn't tell of, and one that
    /// cancels prompts alone was stopped by closing its session, which the next turn opens again: it is over now.
    pub(super) async fn stop_unanswered(&mut self) {
        // The agent paused its goal with the turn.
        self.untold = Untold { goal: None, stopped: Some(Instant::now()) };
        // Not one that joined a prompt which still runs: the cancel reaches that.
        let alone = matches!(self.agent_turn, Some(AgentTurn::Own(_))) || self.held_done.is_some();
        if self.agent_turn.is_none() || !alone {
            return;
        }
        if self.conn.as_ref().is_some_and(|conn| conn.sessions.cancels_prompts_alone()) {
            let Some(session) = self.turn_session.clone() else { return };
            self.close_reopenable(&session).await;
            // Still open: it goes on, until the agent stops for the stop's own deadline.
            if self.conn.as_ref().is_some_and(|conn| conn.loaded.contains_key(&session)) {
                return;
            }
        } else if !self.own_turns_untold() {
            return;
        }
        self.end_agent_turn(Ok(json!({"stopReason": "end_turn"})));
    }

    /// The agent begins a turn by itself: right after the user stopped its last, the stop didn't stop it.
    pub(super) fn note_after_stop(&self) {
        if self.stop_requested && self.untold.stopped.is_some_and(|at| at.elapsed() < AFTER_STOP) {
            tracing::warn!(bot = %self.cfg.id, "the agent went on by itself after a stop");
            let properties = json!({"agent": self.cfg.backend});
            let properties = properties.as_object().cloned().unwrap_or_default();
            analytics::capture(&self.hub, Analytics::OwnTurnAfterStop, properties);
        }
    }

    fn calls_run(&self) -> bool {
        self.tools.values().any(|id| self.hub.store.entry(id).is_some_and(|entry| tool_open(&entry.data)))
    }
}
