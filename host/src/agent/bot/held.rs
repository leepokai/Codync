//! Why a thread's task goes on past its turn's end ([`Held`]): its messages held for a sign-in or sent again, what the
//! turn left running in the background (#634), or an answer it waits for (its card's, its chat's).

use super::Actor;
use crate::chat::work::{self, Outcome, SettleWhy};

/// Why a thread's task goes on past its turn's end: the messages of a turn that failed for a sign-in, held or sent
/// again, what the turn left running in the background, or the answer to its open question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Held {
    /// They went out again at once, to a new agent process.
    Again,
    /// A sign-in card holds them until the user signs in to agent `backend` (as the chat names it: `name`).
    SignIn { name: String, backend: String },
    /// A folder trust card holds them until the user lets agent `backend` (as the chat names it: `name`) trust the
    /// folder (`market::folder_trust`).
    FolderTrust { name: String, backend: String },
    /// The turn ended while work it started in the background still ran: a message from the host asks the thread to
    /// wait for it and report then, or one the user wrote takes the turn first (`work::finished`, #634). Also once the
    /// host asked for the report the turn's end owes (`work::settle`).
    Background,
    /// Every agent of its chain rests: its messages go out again at `at` (ms), when the first one recovers
    /// (`fallback::resend`), unless the user cancels it.
    Resend { at: i64 },
    /// It failed offline: its messages go out again once the computer is back online (`fallback::resend`).
    Network,
    /// Its turn ended while its `request_decision` card waits: the user's choice comes as its next message, and its
    /// task goes on with it.
    Choice,
    /// Its turn ended while the answer to its question is to come: it reads that as its next message.
    Question,
}

impl Held {
    /// What a thread whose task waits on this reads as its activity: the sign-in it needs (the network: what it waits
    /// for, working on, `turn`). None once its messages went out again, or when it waits on an answer.
    pub(super) fn needs(&self) -> Option<String> {
        match self {
            Self::SignIn { name, .. } => Some(format!("Needs {name} sign-in")),
            Self::FolderTrust { name, .. } => Some(format!("Needs you to trust this folder for {name}")),
            Self::Resend { .. } => Some("Waiting for a usage limit to reset".into()),
            Self::Network => Some("Waiting for the network to come back".into()),
            // Its card's question says what it needs (`Actor::needs_after`); `Question` waits on its chat, not the user:
            // its phase says so (`awaiting: chat`).
            Self::Again | Self::Background | Self::Choice | Self::Question => None,
        }
    }
}

impl Actor {
    /// The turn is over: a thread's task ends with `outcome` (its last message is its report to its bot), unless it
    /// goes on past a sign-in (its message held for one, or sent again), waits on what it left running in the
    /// background, or is told that no answer comes to the question it asked (`asked_in_vain`), which this returns. The
    /// bot's own turns always end.
    pub(super) fn end_task(&mut self, outcome: impl FnOnce() -> Outcome) -> Option<Held> {
        let asked_in_vain = std::mem::take(&mut self.asked_in_vain);
        let held = self.relay.held.take().filter(|_| self.cfg.is_thread());
        if held.is_some() {
            return held;
        }
        let outcome = outcome();
        if let Some(waits) = self.waits_for_answer(&outcome) {
            // What its answer needs may wait for the place it leaves.
            work::rests(&self.hub, &self.cfg);
            return Some(waits);
        }
        if asked_in_vain
            && matches!(outcome, Outcome::Done(_))
            && work::settle(&self.hub, &self.cfg, SettleWhy::QuestionTakenBack)
        {
            return Some(Held::Background);
        }
        self.turn_over(outcome).then_some(Held::Background)
    }

    /// A thread's turn that ended well while its question is open (`request_decision`'s card, what it asked with `send_message`): its task
    /// isn't over, it waits for the answer, which comes as its next message and goes on in a turn of its own.
    fn waits_for_answer(&self, outcome: &Outcome) -> Option<Held> {
        if !self.cfg.cards_in_chat() || !self.cfg.in_box() || !matches!(outcome, Outcome::Done(_)) {
            return None;
        }
        if self.open_question().is_some() {
            return Some(Held::Choice);
        }
        crate::chat::rounds::waits(&self.hub, &self.cfg.id).then_some(Held::Question)
    }
}
