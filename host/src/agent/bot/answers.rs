//! The user's answer to a `request_decision` card, on its way to the agent. It is a message like any other, pressed
//! (`from: decision`) or typed, which names its card (`decisionId`). A turn that already runs is handed it at once
//! (`steer`) and never stops for it: where that turn can't take it, it goes first in line and its card says that it waits
//! (`answerWaits`), since an answer pressed there shows nowhere else. A card reads answered only while its asker has the
//! answer or is going to: one the user takes back asks again, one a Stop drops expires.

use super::steer::Otherwise;
use super::{Actor, Queued};
use crate::analytics;
use crate::chat::decision::{self, ANSWER_WAITS, AnswerWait, Expiry};
use crate::store::{Entry, now_ms};

impl Actor {
    /// `Cmd::Send`, once message `entry_id` is in the queue: an answer that found a turn running goes to that turn.
    pub(super) async fn hand_answer_over(&mut self, entry_id: String) {
        if self.queued_at(&entry_id).is_some() && self.is_answer(&entry_id) {
            self.steer(entry_id, Otherwise::Wait).await;
        }
    }

    /// Whether message `entry_id` is the answer of a card that reads answered.
    pub(super) fn is_answer(&self, entry_id: &str) -> bool {
        let store = &self.hub.store;
        store.entry(entry_id).is_some_and(|e| decision::answered_card(store, &e.data).is_some())
    }

    /// Message `entry_id`, if it is an answer, waits for a turn of its own (`why`): its card says so.
    pub(super) fn answer_waits(&self, entry_id: &str, why: AnswerWait) {
        if let Some(answer) = self.hub.store.entry(entry_id) {
            decision::answer_waits(&self.hub, &answer.data, Some(why));
        }
    }

    /// The running turn is over: an answer still in line behind it is with its agent to decide on, or its card says why
    /// it waits. One with neither was never handed to that turn (`missed`), which should stay at zero.
    pub(super) fn mark_missed_answers(&self) {
        // An answer the agent turned down just as its turn ended waits behind a due compaction, its card saying nothing.
        if self.compacting.is_some() {
            return;
        }
        for queued in &self.queue {
            if let Queued::User { entry_id, .. } = queued
                && !self.steers_in_flight.contains_key(entry_id)
                && let Some(answer) = self.hub.store.entry(entry_id)
                && let Some(card) = decision::answered_card(&self.hub.store, &answer.data)
                && card.data[ANSWER_WAITS].is_null()
            {
                decision::answer_waits(&self.hub, &answer.data, Some(AnswerWait::Missed));
            }
        }
    }

    /// The agent has message `e`: if it is an answer, its card no longer says that it waits.
    pub(super) fn answer_heard(&self, e: &Entry) {
        let Some(why) = decision::answer_waits(&self.hub, &e.data, None) else { return };
        let seconds = (now_ms() - e.created_at) / 1000;
        analytics::decision_answer_waited(&self.hub, &self.cfg.backend, self.cfg.chat_kind(), why, seconds);
    }

    /// The user took message `e` back before the agent had it (Remove, Edit, a rewind to before it). If it is an answer,
    /// its card is open again, unless another question took its place meanwhile: one card waits at a time.
    pub(super) fn answer_taken_back(&mut self, e: &Entry) {
        if self.open_card.is_some() || !self.asked.is_empty() {
            decision::unanswered(&self.hub, e, Expiry::AskedAgain);
        } else if let Some(card) = decision::ask_again(&self.hub, e) {
            self.open_again(card);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agent::bot::HostTurn;
    use crate::agent::bot::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
    use crate::chat::calls::context::tests::hub;
    use crate::chat::decision::Answers;
    use crate::store::EntryKind;
    use codync_network::Access;
    use serde_json::{Value, json};

    /// A bot in a turn that nothing holds, whose agent takes a message mid-turn.
    async fn working(name: &str) -> TurboFixture {
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-answers-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create the fixture folder");
        let cfg = turbo_cfg(name, &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        fixture.actor.conn.as_mut().expect("its agent").sessions.steering = true;
        fixture.actor.turn = Some(1);
        fixture
    }

    /// A message of the user's that waits behind the running turn.
    fn waits(actor: &mut Actor, mut data: Value) -> Entry {
        data["status"] = "queued".into();
        let lane = actor.lane.clone();
        let entry = actor.hub.add_entry(&lane, EntryKind::User, 2, &data).expect("saved");
        let text = data["text"].as_str().expect("its words").to_owned();
        actor.queue.push_back(Queued::User { lane, entry_id: entry.id.clone(), text });
        entry
    }

    /// A card that asks "Which?", as `mark` leaves it.
    fn card(actor: &Actor, mark: impl FnOnce(&mut Value)) -> Entry {
        let mut data = decision::card("Which?", &["A".into(), "B".into()], None, Answers::OptionsOrOwnWords);
        mark(&mut data);
        actor.hub.add_entry(&actor.lane, EntryKind::Notice, 1, &data).expect("saved")
    }

    fn data_of(actor: &Actor, e: &Entry) -> Value {
        actor.hub.store.entry(&e.id).expect("still there").data
    }

    fn queue(actor: &Actor) -> Vec<&str> {
        let ids = actor.queue.iter().map(|q| match q {
            Queued::User { entry_id, .. } => entry_id.as_str(),
            _ => "another turn",
        });
        ids.collect()
    }

    /// An outside app's pick held stricter than the running turn is no way into it: it waits for a turn of its own,
    /// where it was in line. The user's own press joins.
    #[tokio::test]
    async fn an_answer_held_stricter_than_the_turn_neither_joins_nor_stops_it() {
        let mut fixture = working("held").await;
        let actor = &mut fixture.actor;
        let earlier = waits(actor, json!({"text": "Also the docs"}));
        let picked = card(actor, |data| decision::mark_answered(data, "B"));
        let held = waits(actor, json!({"text": "B", "decisionId": picked.id, "level": "ask"}));
        actor.hand_answer_over(held.id.clone()).await;
        assert!(actor.steers_in_flight.is_empty() && !actor.stop_requested);
        assert_eq!(queue(actor), [&earlier.id, &held.id]);
        assert_eq!(data_of(actor, &picked)[ANSWER_WAITS], "held");

        let pressed = card(actor, |data| decision::mark_answered(data, "A"));
        let press = waits(actor, json!({"text": "A", "from": "decision", "decisionId": pressed.id}));
        actor.hand_answer_over(press.id.clone()).await;
        assert!(actor.steers_in_flight.contains_key(&press.id), "the agent has it");
        assert!(data_of(actor, &pressed)[ANSWER_WAITS].is_null(), "nothing says it waits meanwhile");
    }

    /// A turn that isn't the user's (the host's here) doesn't take the answer: it goes before what the user wrote
    /// earlier, and an ordinary message stays where it is.
    #[tokio::test]
    async fn an_answer_goes_first_behind_a_turn_that_isnt_the_users() {
        let mut fixture = working("other-turn").await;
        let actor = &mut fixture.actor;
        actor.host_turn = Some(HostTurn::Opening);
        let earlier = waits(actor, json!({"text": "Also the docs"}));
        let answered = card(actor, |data| decision::mark_answered(data, "B"));
        let answer = waits(actor, json!({"text": "B", "from": "decision", "decisionId": answered.id}));
        actor.hand_answer_over(earlier.id.clone()).await;
        assert_eq!(queue(actor), [&earlier.id, &answer.id]);
        actor.hand_answer_over(answer.id.clone()).await;
        assert_eq!(queue(actor), [&answer.id, &earlier.id]);
        assert_eq!(data_of(actor, &answered)[ANSWER_WAITS], "other_turn");
        assert!(!actor.stop_requested);
    }

    /// An answer in line that no one handed to the turn shows once that turn is over; one the agent still decides on, or
    /// one left waiting for a reason, is none.
    #[tokio::test]
    async fn an_answer_never_handed_to_the_turn_is_marked_once_it_is_over() {
        let mut fixture = working("missed").await;
        let actor = &mut fixture.actor;
        let mut answered = |text: &str| {
            let card = card(actor, |data| decision::mark_answered(data, text));
            let answer = waits(actor, json!({"text": text, "from": "decision", "decisionId": card.id}));
            (card, answer)
        };
        let ((missed, _), (deciding, handed), (held, waiting)) = (answered("A"), answered("B"), answered("Neither"));
        actor.hand_answer_over(handed.id.clone()).await;
        actor.answer_waits(&waiting.id, AnswerWait::Held);
        actor.mark_missed_answers();
        assert_eq!(data_of(actor, &missed)[ANSWER_WAITS], "missed");
        assert!(data_of(actor, &deciding)[ANSWER_WAITS].is_null());
        assert_eq!(data_of(actor, &held)[ANSWER_WAITS], "held");
    }

    /// Stop comes before the agent said whether it takes a message the user took back: its words leave the task too.
    #[tokio::test]
    async fn words_taken_back_as_the_agent_decides_leave_the_task_at_a_stop() {
        let mut fixture = working("taken-back").await;
        let actor = &mut fixture.actor;
        let asked = card(actor, |data| decision::mark_answered(data, "A"));
        let press = waits(actor, json!({"text": "A", "from": "decision", "decisionId": asked.id}));
        actor.hand_answer_over(press.id.clone()).await;
        assert!(actor.steers_in_flight.contains_key(&press.id), "the agent has it");
        actor.cfg.thread_of = Some("b1".into());
        let said = json!({"by": {"kind": "app", "label": "Linear"}, "text": "A", "entry": press.id});
        let task = json!({"id": "t", "title": "t", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
            "thread": actor.cfg.id, "later": [said]});
        actor.hub.store.kv_set("work.b1", &json!([task]).to_string()).expect("saved");
        let words = |actor: &Actor| actor.hub.store.kv_get("work.b1").expect("its box").contains("Linear");
        actor.unqueue(&press.id);
        assert!(words(actor), "the agent may have taken it");
        actor.cancel_waiting(actor.hub.store.entry(&press.id).expect("still there"));
        assert!(!words(actor));
    }

    /// One card waits at a time: an answer taken back once the bot asked something else leaves its card expired.
    #[tokio::test]
    async fn an_answer_taken_back_after_another_question_expires_its_card() {
        let mut fixture = working("asked-again").await;
        let actor = &mut fixture.actor;
        let first = card(actor, |data| decision::mark_answered(data, "B"));
        let answer = waits(actor, json!({"text": "B", "from": "decision", "decisionId": first.id}));
        let second = card(actor, |_| {});
        actor.open_again(second.clone());
        actor.unqueue(&answer.id);
        let expired = data_of(actor, &first);
        assert_eq!((expired["status"].as_str(), expired["selected"].as_str()), (Some("expired"), None));
        assert!(!expired["text"].as_str().expect("its text").contains("Answered"), "{expired}");
        assert_eq!(data_of(actor, &second)["status"], "pending");
        assert_eq!(actor.open_card.as_ref().map(|open| open.id.as_str()), Some(second.id.as_str()));
    }

    /// A rewind that takes the waiting answer but not its card (asked in the turn before) leaves the card asking.
    #[tokio::test]
    async fn a_rewind_to_an_answer_that_waited_asks_again() {
        let mut fixture = working("rewound").await;
        let actor = &mut fixture.actor;
        actor.turn = None;
        let asked = card(actor, |data| decision::mark_answered(data, "Neither"));
        let answer = waits(actor, json!({"text": "Neither", "decisionId": asked.id}));
        let (reply, rewound) = tokio::sync::oneshot::channel();
        actor.rewind(&answer.id, false, reply).await;
        rewound.await.expect("answered").expect("rewound");
        assert!(actor.queue.is_empty());
        let asks = data_of(actor, &asked);
        assert_eq!((asks["status"].as_str(), asks["selected"].as_str()), (Some("pending"), None));
        assert_eq!(actor.open_card.as_ref().map(|open| open.id.as_str()), Some(asked.id.as_str()));
    }
}
