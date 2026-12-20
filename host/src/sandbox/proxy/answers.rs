//! What the user answered about the domains one bot or thread wanted to reach, and the connections that wait for an
//! answer. The bot's actor owns it, so it outlives the agent's process; nothing of it is saved: after a host restart the
//! card shows again.

use crate::LockExt;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;
use tokio::sync::watch;

/// The choices on a network card; the wire names are its options' ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Answer {
    /// Until the turn ends: a program opens many connections to one domain.
    Once,
    /// Until the conversation is started afresh.
    Conversation,
    /// The domain goes on the bot's list.
    Always,
    /// Refused until the turn ends, so a program that tries again doesn't ask again.
    Deny,
}

impl Answer {
    pub(crate) fn of(option: &str) -> Option<Self> {
        serde_json::from_value(option.into()).ok()
    }
}

/// How a connection waits for the user.
pub(super) enum Asked {
    /// No one can be asked now (no turn runs).
    Nobody,
    /// The first to ask for this domain: its card is still to be shown.
    First(watch::Receiver<Option<bool>>),
    /// Its card is up.
    Waiting(watch::Receiver<Option<bool>>),
}

#[derive(Default)]
pub(crate) struct Answers(Mutex<State>);

#[derive(Default)]
struct State {
    asking: bool,
    conversation: BTreeSet<String>,
    turn: BTreeMap<String, bool>,
    waiting: HashMap<String, watch::Sender<Option<bool>>>,
}

impl State {
    fn settle(&mut self, host: &str, allowed: bool) {
        if let Some(waiting) = self.waiting.remove(host) {
            let _ = waiting.send(Some(allowed));
        }
    }
}

impl Answers {
    /// The agent works on a turn from now on, so the user can be asked.
    pub(crate) fn turn_began(&self) {
        self.0.locked().asking = true;
    }

    /// Whether the user can be asked now.
    #[cfg(all(test, unix))]
    pub(crate) fn asks(&self) -> bool {
        self.0.locked().asking
    }

    /// The turn is over: what waited is refused, and what held only for it is forgotten.
    pub(crate) fn turn_ended(&self) {
        let mut state = self.0.locked();
        state.asking = false;
        state.turn.clear();
        for (_, waiting) in state.waiting.drain() {
            let _ = waiting.send(Some(false));
        }
    }

    /// The conversation starts afresh.
    pub(crate) fn forget(&self) {
        self.0.locked().conversation.clear();
    }

    /// The user's answer about `host`, for what waits on it and what comes next.
    pub(crate) fn answer(&self, host: &str, answer: Answer) {
        let mut state = self.0.locked();
        match answer {
            // One that comes after the turn ended (a card too late to show) holds for no turn: the next one asks.
            Answer::Once | Answer::Deny if !state.asking => {}
            Answer::Once | Answer::Deny => {
                state.turn.insert(host.to_owned(), answer == Answer::Once);
            }
            Answer::Conversation => {
                state.conversation.insert(host.to_owned());
                state.turn.remove(host);
            }
            // The list has it, and alone says so: taken off there, it is closed again.
            Answer::Always => {
                state.turn.remove(host);
            }
        }
        state.settle(host, answer != Answer::Deny);
    }

    /// What was answered about `host` already, if it still holds.
    pub(super) fn standing(&self, host: &str) -> Option<bool> {
        let state = self.0.locked();
        state.turn.get(host).copied().or_else(|| state.conversation.contains(host).then_some(true))
    }

    /// Waits for the answer about `host`, with any other connection to it.
    pub(super) fn ask(&self, host: &str) -> Asked {
        let mut state = self.0.locked();
        if let Some(waiting) = state.waiting.get(host) {
            return Asked::Waiting(waiting.subscribe());
        }
        if !state.asking {
            return Asked::Nobody;
        }
        let (waiting, answer) = watch::channel(None);
        state.waiting.insert(host.to_owned(), waiting);
        Asked::First(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(answers: &Answers, host: &str) -> watch::Receiver<Option<bool>> {
        match answers.ask(host) {
            Asked::First(answer) => answer,
            _ => panic!("the first to ask"),
        }
    }

    #[test]
    fn one_domain_asks_once_and_its_answer_reaches_every_connection() {
        let answers = Answers::default();
        assert!(matches!(answers.ask("a.com"), Asked::Nobody), "no turn, no one to ask");
        answers.turn_began();
        let one = first(&answers, "a.com");
        let Asked::Waiting(two) = answers.ask("a.com") else { panic!("its card is up") };
        answers.answer("a.com", Answer::Once);
        assert_eq!((*one.borrow(), *two.borrow()), (Some(true), Some(true)));
        assert_eq!(answers.standing("a.com"), Some(true));
        answers.turn_ended();
        assert_eq!(answers.standing("a.com"), None, "once is this turn's");
    }

    #[test]
    fn a_denied_domain_stays_denied_for_the_turn_and_an_open_card_is_refused_at_its_end() {
        let answers = Answers::default();
        answers.turn_began();
        first(&answers, "a.com");
        answers.answer("a.com", Answer::Deny);
        assert_eq!(answers.standing("a.com"), Some(false));
        let open = first(&answers, "b.com");
        answers.turn_ended();
        assert_eq!(*open.borrow(), Some(false));
        answers.turn_began();
        first(&answers, "b.com");
    }

    #[test]
    fn a_domain_refused_after_the_turn_ended_is_asked_about_in_the_next() {
        let answers = Answers::default();
        answers.turn_began();
        let late = first(&answers, "a.com");
        answers.turn_ended();
        assert_eq!(*late.borrow(), Some(false));
        // Its card came too late to be shown (`Actor::ask_to_reach`).
        answers.answer("a.com", Answer::Deny);
        answers.turn_began();
        assert_eq!(answers.standing("a.com"), None, "nobody was asked");
        first(&answers, "a.com");
    }

    #[test]
    fn a_conversations_domains_last_until_it_starts_afresh() {
        let answers = Answers::default();
        answers.turn_began();
        answers.answer("a.com", Answer::Conversation);
        answers.turn_ended();
        assert_eq!(answers.standing("a.com"), Some(true));
        answers.forget();
        assert_eq!(answers.standing("a.com"), None);
    }

    #[test]
    fn the_cards_option_ids_are_the_answers() {
        assert_eq!(Answer::of("always"), Some(Answer::Always));
        assert_eq!(Answer::of("allow"), None);
    }
}
