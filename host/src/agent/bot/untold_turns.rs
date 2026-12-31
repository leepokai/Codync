//! Turns an agent begins by itself and never says so ([`Capabilities::own_turns_untold`]): Kilo and `DeepSeek` Harness go on
//! towards a goal of the session's with the updates a prompt's turn has, and nothing tells that one began or ended. What
//! only a turn does begins one here, and quiet after a message that closes it ends it; in between it is a turn of the
//! agent's own as any other (`background_tasks`).
//!
//! [`Capabilities::own_turns_untold`]: codync_agent::acp::Capabilities::own_turns_untold

use super::Actor;
use super::background_tasks::{AgentTurn, OwnTurn, Rest, finished};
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
/// How long after its last message one of the user's that waits goes first: the agent may be in the middle of what it
/// says until then, and Kilo begins its next round later.
const YIELD: Duration = Duration::from_secs(3);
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
    pub(super) fn own_turns_untold(&self) -> bool {
        self.conn.as_ref().is_some_and(|conn| conn.sessions.own_turns_untold())
    }

    /// Whether the running turn is one the agent began and doesn't tell of.
    fn in_untold_turn(&self) -> bool {
        matches!(self.agent_turn, Some(AgentTurn::Own(_))) && self.own_turns_untold()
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
        if !self.in_untold_turn() || self.stop_requested {
            return;
        }
        let wait = if self.untold.goal.is_some() { LONGEST_THOUGHT } else { QUIET };
        self.own_turn_rest =
            (closes && !self.calls_run()).then(|| Rest::new(wait, Ok(finished())).yielding_after(YIELD));
    }

    /// A tool call of the running turn, which may say how the session's goal stands.
    pub(super) fn hear_of_goal(&mut self, call: &ToolCall) {
        if self.own_turns_untold()
            && let Some(goes_on) = goal_goes_on(call)
        {
            self.untold.goal = self.turn_session.clone().filter(|_| goes_on);
        }
    }

    /// The agent has `session` open no more, or none (`None`): it opens it again with its goal, which it doesn't go on with
    /// by itself then.
    pub(super) fn goal_disarmed(&mut self, session: Option<&str>) {
        if session.is_none() || session == self.untold.goal.as_deref() {
            self.untold.goal = None;
        }
    }

    /// On the actor's tick: a goal the agent goes on with is its turn before it says a word, and one that went quiet
    /// for longer than any thought takes is over.
    pub(super) async fn tend_untold(&mut self) {
        let goes_on = self.untold.goal.is_some() && self.untold.goal == self.session_id;
        if goes_on && self.queue.is_empty() && self.untold_may_begin() {
            return self.begin_untold().await;
        }
        if self.in_untold_turn() && self.heard.elapsed() >= LONGEST_THOUGHT && !self.calls_run() {
            self.untold.goal = None;
            self.end_agent_turn(Ok(finished()));
        }
    }

    /// No prompt answers a turn the agent runs by itself. A quiet spell can be the gap before the next goal
    /// round, so close the session where needed before letting the chat go idle, even during a rest.
    pub(super) async fn stop_unanswered(&mut self, deadline: Instant) {
        self.untold = Untold { goal: None, stopped: Some(Instant::now()) };
        if self.own_turn_alone().is_some() && self.conn.as_ref().is_some_and(|c| c.sessions.stop_own_turn_by_closing())
        {
            let Some(session) = self.turn_session.clone() else { return };
            // A close can wait for the agent's tools. Keep the stop's deadline, not the longer session timeout.
            let closed = tokio::time::timeout_at(deadline.into(), self.close_reopenable(&session)).await;
            if closed.is_err() || self.conn.as_ref().is_some_and(|c| c.loaded.contains_key(&session)) {
                // A failed close must not let a resting turn end while its agent is still running.
                self.own_turn_rest = None;
                return;
            }
        } else if !self.in_untold_turn() {
            return self.end_rested_turn();
        }
        self.end_agent_turn(Ok(finished()));
    }

    /// The agent begins a turn by itself: right after the user stopped its last, the stop didn't stop it.
    pub(super) fn note_after_stop(&self) {
        if self.stop_requested && self.untold.stopped.is_some_and(|at| at.elapsed() < AFTER_STOP) {
            tracing::warn!(bot = %self.cfg.id, "the agent went on by itself after a stop");
            let properties = json!({"agent": self.cfg.backend});
            analytics::capture(
                &self.hub,
                Analytics::OwnTurnAfterStop,
                properties.as_object().cloned().unwrap_or_default(),
            );
        }
    }

    fn calls_run(&self) -> bool {
        self.tools.values().any(|id| self.hub.store.entry(id).is_some_and(|entry| tool_open(&entry.data)))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::queue::turbo_tests::{calls, finish, wait_for_calls};
    use super::super::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
    use super::*;
    use tokio::sync::mpsc;

    /// A bot on `DeepSeek` Harness, whose goal tools said that it goes on with a goal of its chat's session.
    async fn goes_on(id: &str) -> TurboFixture {
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-{id}-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = turbo_cfg(id, &dir, None, false);
        let mut fixture = turbo_test_actor(hub, cfg, &dir, codync_network::Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let conn = actor.conn.as_mut().expect("connected");
        conn.sessions.name = Some("deepseek-harness-acp".into());
        conn.loaded.insert(SID.into(), Instant::now());
        actor.untold.goal = Some(SID.into());
        fixture
    }

    /// Whether the bot works on a turn of its agent's own after the actor's next tick.
    async fn works(actor: &mut Actor) -> bool {
        actor.tend_own_turn().await;
        actor.agent_turn.is_some()
    }

    #[tokio::test]
    async fn an_agent_silent_for_longer_than_any_thought_goes_on_no_more() {
        let mut fixture = goes_on("goal-silent").await;
        let actor = &mut fixture.actor;
        assert!(works(actor).await, "a goal it goes on with is its turn");
        // Its last message was that long ago.
        actor.heard = Instant::now().checked_sub(LONGEST_THOUGHT).expect("a time before");
        actor.own_turn_rest = Some(Rest::new(Duration::ZERO, Ok(finished())));
        assert!(!works(actor).await);
        actor.turn = None;
        assert!(!works(actor).await, "and begins no other");
    }

    #[tokio::test]
    async fn an_agent_that_lost_its_session_doesnt_go_on_with_its_goal() {
        let mut fixture = goes_on("goal-lost").await;
        let actor = &mut fixture.actor;
        actor.background_lost();
        assert!(!works(actor).await, "its process ended");

        actor.untold.goal = Some(SID.into());
        actor.goal_disarmed(Some("a routine's"));
        assert!(works(actor).await, "another session ended");
        actor.end_agent_turn(Ok(finished()));
        actor.turn = None;
        actor.goal_disarmed(Some(SID));
        assert!(!works(actor).await, "its session ended");
    }

    /// The reply is there and the host hasn't begun the next round: the agent works on it all the same.
    #[tokio::test]
    async fn a_stop_between_two_rounds_ends_the_goal_as_one_in_a_round_does() {
        let mut fixture = goes_on("goal-stopped-between").await;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        fixture.actor.done_tx = Some(done_tx.clone());
        fixture.actor.stop().await;
        assert!(!works(&mut fixture.actor).await, "the next round doesn't go on");
        for method in ["session/cancel", "session/close"] {
            wait_for_calls(&fixture.log, method, 1, "the agent is told").await;
        }
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(!works(&mut fixture.actor).await && fixture.actor.turn.is_none(), "and none follows");
    }

    /// The agent answered the prompt, and went on, before it could hear the Stop: the host still had that turn.
    #[tokio::test]
    async fn a_stop_that_crosses_a_prompts_answer_ends_the_goal_too() {
        for (answer, goes_on_after) in [("end_turn", true), ("cancelled", false)] {
            let mut fixture = goes_on("goal-stopped-late").await;
            let (done_tx, mut done_rx) = mpsc::unbounded_channel();
            fixture.actor.done_tx = Some(done_tx.clone());
            fixture.actor.turn = Some(1);
            fixture.actor.stop().await;
            done_tx.send(Ok(json!({"stopReason": answer}))).expect("the turn ends");
            finish(&mut fixture, &done_tx, &mut done_rx).await;
            assert!(!works(&mut fixture.actor).await, "{answer}: no round goes on");
            if goes_on_after {
                wait_for_calls(&fixture.log, "session/close", 1, "the round is stopped").await;
            } else {
                // Stopped in time, the agent gave the goal up with its prompt, and the session stays open.
                assert!(fixture.actor.conn.as_ref().expect("connected").loaded.contains_key(SID));
            }
            fixture.release_search_path();
        }
    }

    /// Kilo waits for seconds between two rounds, and says nothing of it.
    #[tokio::test]
    async fn a_stop_reaches_an_agent_that_may_wait_for_its_next_round() {
        let mut fixture = goes_on("goal-waits").await;
        let actor = &mut fixture.actor;
        actor.conn.as_mut().expect("connected").sessions.name = Some("Kilo".into());
        actor.untold.goal = None;
        actor.stop().await;
        wait_for_calls(&fixture.log, "session/cancel", 1, "the agent is told").await;
        assert!(fixture.actor.turn.is_none(), "nothing shows for it");
        assert!(calls(&fixture.log).iter().all(|call| call["method"] != "session/close"));
    }
}
