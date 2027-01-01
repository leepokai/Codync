//! Turns an agent begins by itself and never says so ([`Capabilities::own_turns_untold`]): Kilo and `DeepSeek` Harness go on
//! towards a goal of the session's with the updates a prompt's turn has, and nothing tells that one began or ended. What
//! only a turn does begins one here, and quiet after a message that closes it ends it; in between it is a turn of the
//! agent's own as any other (`background_tasks`).
//!
//! [`Capabilities::own_turns_untold`]: codync_agent::acp::Capabilities::own_turns_untold

use super::background_tasks::{AgentTurn, OwnTurn, Rest, finished};
use super::turn::tool_open;
use super::{Actor, Done};
use codync_agent::acp::own_turns::goal_goes_on;
use codync_agent::acp::{Incoming, StopReason};
use codync_agent::events::{Event, ToolCall};
use std::time::{Duration, Instant};

/// How long after its last message such a turn is over: Kilo begins its next round some five seconds after one.
const QUIET: Duration = Duration::from_secs(15);
/// How long after its last word a message is one of its own, not more of the last one.
const APART: Duration = Duration::from_secs(1);
/// How long after its last message one of the user's that waits goes first, on an agent that doesn't queue it
/// ([`Capabilities::queues_prompts`]): it may be in the middle of what it says until then, and Kilo begins its next round
/// later.
///
/// [`Capabilities::queues_prompts`]: codync_agent::acp::Capabilities::queues_prompts
const YIELD: Duration = Duration::from_secs(3);
/// How long an agent that said it goes on, or is in the middle of a turn, may say nothing: `DeepSeek` Harness sends a
/// message once it is whole, so a long thought is silent.
const LONGEST_THOUGHT: Duration = Duration::from_mins(10);
/// How long after a stop what still comes is the end of what was stopped.
const TRAILING: Duration = Duration::from_secs(3);

/// What is known of such an agent between its turns.
#[derive(Default)]
pub(super) struct Untold {
    /// The session whose goal its agent goes on with by itself, as its goal tools said last.
    goal: Option<String>,
    /// When it was last told to stop.
    stopped: Option<Instant>,
}

impl Actor {
    pub(super) fn own_turns_untold(&self) -> bool {
        self.conn.as_ref().is_some_and(|conn| conn.sessions.own_turns_untold())
    }

    fn queues_prompts(&self) -> bool {
        self.conn.as_ref().is_some_and(|conn| conn.sessions.queues_prompts())
    }

    /// Whether the running turn is one the agent began and doesn't tell of.
    fn in_untold_turn(&self) -> bool {
        matches!(self.agent_turn, Some(AgentTurn::Own(_))) && self.own_turns_untold()
    }

    /// Whether `inc`, which came with no turn running, shows that the agent began one by itself: it says or does
    /// something, or asks for a permission.
    pub(super) fn begins_untold(&self, inc: &Incoming) -> bool {
        let trails = self.untold.stopped.is_some_and(|at| at.elapsed() < TRAILING);
        if trails || !self.untold_may_begin() {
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
        self.turn.is_none() && self.in_place.is_none() && self.session_id.is_some() && self.own_turns_untold()
    }

    /// Whether the agent goes on with a goal of the chat's session by itself, as its goal tools said last.
    pub(super) fn goes_on_untold(&self) -> bool {
        self.untold.goal.is_some() && self.untold.goal == self.session_id
    }

    pub(super) async fn begin_untold(&mut self) {
        let session = self.session_id.clone();
        self.agent_turn_began(OwnTurn::goal("untold", session.as_deref())).await;
    }

    /// The running turn's agent begins to say or do something, not recorded yet: in a turn of its own that it doesn't
    /// tell of, what comes after a pause begins its next round.
    pub(super) fn untold_goes_on(&mut self) {
        if self.own_turn_rest.is_none() || self.heard.elapsed() < APART || !self.own_turns_untold() {
            return;
        }
        // Kilo sends a word at a time, so there it may be a slow one of the same message.
        if self.queues_prompts() {
            self.count_passed_message();
        }
        self.part_text();
    }

    /// The running turn's agent said or did something, handled by now: in a turn of its own that it doesn't tell of, a
    /// message or a refused call (`closes`) with no call running may be its last.
    pub(super) fn untold_went_on(&mut self, closes: bool) {
        if !self.in_untold_turn() || self.stop_requested {
            return;
        }
        let wait = if self.untold.goal.is_some() { LONGEST_THOUGHT } else { QUIET };
        let quiet = if self.queues_prompts() { Duration::ZERO } else { YIELD };
        self.own_turn_rest =
            (closes && !self.calls_run()).then(|| Rest::new(wait, Ok(finished())).yielding_after(quiet));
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

    /// The prompt was answered: one that was cancelled took the goal with it.
    pub(super) fn goal_after(&mut self, answer: &Done) {
        if answer.as_ref().is_ok_and(|answer| StopReason::of(answer) == StopReason::Cancelled) {
            self.untold.goal = None;
        }
    }

    /// On the actor's tick: a goal the agent goes on with is its turn before it says a word, and one that went quiet
    /// for longer than any thought takes is over.
    pub(super) async fn tend_untold(&mut self) {
        if self.goes_on_untold() && self.queue.is_empty() && self.untold_may_begin() {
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
        self.untold.stopped = Some(Instant::now());
        if self.own_turn_alone().is_some() && self.conn.as_ref().is_some_and(|c| c.sessions.stop_own_turn_by_closing())
        {
            let Some(session) = self.turn_session.clone() else { return };
            if !self.closes_by(&session, deadline).await {
                // A failed close must not let a resting turn end while its agent is still running.
                self.own_turn_rest = None;
                return;
            }
        } else if !self.in_untold_turn() {
            return self.end_rested_turn();
        }
        self.end_agent_turn(Ok(finished()));
    }

    /// The user presses Stop while no turn runs. An agent that tells of its rounds is stopped as it begins the next
    /// (`agent_turn_began`): with none running, OpenCode and Qwen Code ignore a cancel, and Codex's adapter would take it
    /// for the next message's. One that doesn't may be at work on it, or about to be, and hears of the Stop now.
    pub(super) async fn stop_untold(&mut self) {
        if !self.untold_may_begin() {
            return;
        }
        if self.goes_on_untold() {
            return self.begin_untold().await;
        }
        self.untold.stopped = Some(Instant::now());
        if let (Some(conn), Some(session)) = (&self.conn, &self.session_id) {
            // Only an agent that exited can't be told, and it goes on with nothing.
            let _ = conn.acp.session(session).cancel().await;
        }
    }

    /// Whether a call of the running turn is still open.
    pub(super) fn calls_run(&self) -> bool {
        self.tools.values().any(|id| self.hub.store.entry(id).is_some_and(|entry| tool_open(&entry.data)))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::queue::turbo_tests::{finish, hears, says, wait_for_calls, writes};
    use super::super::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
    use super::*;
    use crate::store::EntryKind;
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    /// A bot on `DeepSeek` Harness, whose goal tools said that it goes on with a goal of its chat's session.
    async fn goes_on(id: &str) -> TurboFixture {
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-{id}-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let mut cfg = turbo_cfg(id, &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub, cfg, &dir, codync_network::Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let conn = actor.conn.as_mut().expect("connected");
        conn.sessions.name = Some("deepseek-harness-acp".into());
        conn.loaded.insert(SID.into(), Instant::now());
        conn.mode_set.insert(SID.into());
        actor.untold.goal = Some(SID.into());
        fixture
    }

    /// Whether the bot works on a turn of its agent's own after the actor's next tick.
    async fn works(actor: &mut Actor) -> bool {
        actor.tend_own_turn().await;
        actor.agent_turn.is_some()
    }

    /// What the agent says in round `round`, whole as `DeepSeek` Harness sends it.
    fn step(round: u32) -> Value {
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": format!("step {round}")}})
    }

    /// The agent is in its next round by the time the host has read the last one's word, and may say another before the
    /// message is on its way.
    #[tokio::test]
    async fn a_message_goes_out_behind_the_agents_last_word_and_the_next_is_part_of_its_turn() {
        let mut fixture = goes_on("goal-message").await;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        let (agent, rx) = mpsc::unbounded_channel();
        let actor = &mut fixture.actor;
        actor.done_tx = Some(done_tx.clone());
        actor.conn.as_mut().expect("connected").rx = rx;
        assert!(works(actor).await);
        hears(actor, step(1)).await;
        writes(actor, "and now?");
        assert!(!works(actor).await, "it goes next");
        agent.send(says(&step(2))).expect("the host listens");
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        let actor = &mut fixture.actor;
        assert!(actor.queue.is_empty() && actor.prompt_id.is_some(), "the message went out");
        actor.flush(true);
        let chat = actor.hub.store.history(&actor.cfg.id, i64::MAX, 50).expect("the chat");
        let said = chat.iter().filter(|e| e.kind == EntryKind::Agent.as_str());
        let said: Vec<_> = said.map(|e| (e.data["text"].as_str().expect("text"), e.data["final"] == true)).collect();
        assert_eq!(said, [("step 1", true), ("step 2", false)], "a reply, and what is no part of it");
    }

    #[tokio::test]
    async fn a_message_two_rounds_it_doesnt_tell_of_went_ahead_of_is_counted_once() {
        let mut fixture = goes_on("goal-passed").await;
        let actor = &mut fixture.actor;
        assert!(works(actor).await);
        hears(actor, step(1)).await;
        writes(actor, "and now?");
        for round in 2..=4 {
            actor.heard = Instant::now().checked_sub(APART).expect("a time before");
            let thought = json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "next"}});
            hears(actor, thought).await;
            hears(actor, step(round)).await;
        }
        let events = crate::analytics::tests::drained(&actor.hub);
        assert_eq!(events.iter().filter(|event| event["event"] == "own_turn_before_message").count(), 1);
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
        let closed = wait_for_calls(&fixture.log, "session/close", 0, "those so far").await;
        assert!(closed.is_empty(), "its session stays open");
    }
}
