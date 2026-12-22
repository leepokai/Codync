//! Rounds on a hub whose forks don't run: what is due, what a question comes to and how a round ends.

use super::*;
use crate::store::rounds::{Back, State, Via};

/// A question thread `thread` asked bot `a` waits, under `id`, for its answer.
pub fn put_waiting(hub: &Hub, id: &str, thread: &str) {
    put(hub, question(id, "a", 0), |question| {
        thread.clone_into(&mut question.asker);
        question.waiter = Some(thread.to_owned());
    });
}

/// Somebody asked `recipient` something at `asked_at` (ms), under `id`.
pub fn put_asked(hub: &Hub, id: &str, recipient: &str, asked_at: i64) {
    put(hub, question(id, recipient, asked_at), |_| {});
}

fn put(hub: &Hub, mut question: Question, edit: impl FnOnce(&mut Question)) {
    edit(&mut question);
    hub.change_rounds(|c| c.save(&question)).expect("saved");
}

fn question(id: &str, recipient: &str, asked_at: i64) -> Question {
    Question {
        id: id.to_owned(),
        page: "page".to_owned(),
        round: 1,
        entry: String::new(),
        asker: "asker".to_owned(),
        from: None,
        recipient: recipient.to_owned(),
        name: recipient.to_owned(),
        state: State::Waiting,
        reason: None,
        detail: None,
        for_question: None,
        via: Via::ToBot,
        lead: None,
        back: Back::Bot { bot: "asker".to_owned() },
        hops: 1,
        links: vec![],
        waiter: None,
        begun: false,
        under_way: None,
        answer: None,
        held: Level::Allow,
        heard: false,
        letter: None,
        asked_at,
        ended_at: None,
    }
}
