//! Admission, capacity and the hop limit for bot messages.

use crate::LockExt;
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

const MAX_REQUEST_HOPS: u8 = 8;
const _: () = assert!(MAX_REQUEST_HOPS == 8, "limit::NOTICE and its translations say 8");
/// Requests between this computer's bots that wait for their recipients to start them, host-wide.
const MAX_PENDING_MESSAGES: usize = 64;
pub(super) const MAX_PENDING_MESSAGES_PER_SENDER: usize = 16;

/// Which queue a refused message found full: the `queue` of `bot_message_queue_full`. Only requests that wait to
/// start fill them: a recipient taking one gives its place back (`MessageLifetime::start`).
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Full {
    Sender,
    Host,
}

impl std::fmt::Display for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sender => write!(
                f,
                "{MAX_PENDING_MESSAGES_PER_SENDER} of your requests already wait for their recipients to start them: send more once some start (each one's reply comes back to you as a turn)"
            ),
            Self::Host => write!(
                f,
                "{MAX_PENDING_MESSAGES} bot requests already wait to start on this computer: try again once some start"
            ),
        }
    }
}

impl std::error::Error for Full {}

/// Nothing waits on a message, so there is no wait graph: capacity and the chain's hop count
/// bound what bots can start.
#[derive(Default)]
pub struct Requests(pub(super) Mutex<RequestState>);

/// A running turn, as bot messages see it.
#[derive(Clone, Copy)]
pub enum Turn {
    /// A turn in the bot's own chat, `hops` handoffs into a chain (0 for the user's own turn).
    Chat(u8),
    /// Answering another bot's request: the answer goes back in its reply, so it messages no one.
    Request,
}

#[derive(Default)]
pub(super) struct RequestState {
    /// Bots in a turn.
    pub(super) active: HashMap<String, Turn>,
    pub(super) messages: usize,
    pub(super) messages_by_sender: HashMap<String, usize>,
    /// Turns whose chain already stopped at the hop limit: the user gets one notice per turn.
    stopped: HashSet<String>,
    /// Bots whose last turn, now ended, answered another bot's request: that reply already went back (#725).
    replied: HashSet<String>,
}

impl Requests {
    #[cfg(test)]
    pub(super) fn reserve_message(&self, from: &str) -> Result<u8> {
        self.reserve_message_in(from, from)
    }

    /// Takes one of `from`'s places for a message it sends from `turn`'s running turn: its own, or that of a thread of
    /// its that acts as it. The chain's hops so far are that turn's.
    pub(super) fn reserve_message_in(&self, from: &str, turn: &str) -> Result<u8> {
        let mut state = self.0.locked();
        let hops = state.next_hop(turn)?;
        if state.messages >= MAX_PENDING_MESSAGES {
            return Err(Full::Host.into());
        }
        let count = state.messages_by_sender.entry(from.to_owned()).or_default();
        if *count >= MAX_PENDING_MESSAGES_PER_SENDER {
            return Err(Full::Sender.into());
        }
        *count += 1;
        state.messages += 1;
        Ok(hops)
    }

    /// Takes `from`'s place again for a message the last host process admitted (`restart`): past the limits, which
    /// held when it came in.
    pub(super) fn readmit(&self, from: &str) {
        let mut state = self.0.locked();
        *state.messages_by_sender.entry(from.to_owned()).or_default() += 1;
        state.messages += 1;
    }

    pub(super) fn release_message(&self, from: &str) {
        let mut state = self.0.locked();
        state.messages -= 1;
        if let Some(count) = state.messages_by_sender.get_mut(from) {
            *count -= 1;
            if *count == 0 {
                state.messages_by_sender.remove(from);
            }
        }
    }

    pub fn start_turn(&self, bot: &str, turn: Turn) {
        let mut state = self.0.locked();
        state.active.insert(bot.to_owned(), turn);
        state.stopped.remove(bot);
        state.replied.remove(bot);
    }

    /// Whether `turn`'s running turn may make no more handoffs.
    pub(super) fn at_hop_limit(&self, turn: &str) -> bool {
        self.0.locked().at_hop_limit(turn)
    }

    /// Whether this is the first time `turn`'s running turn was stopped at a limit: the user gets one notice a turn.
    pub(super) fn first_stop(&self, turn: &str) -> bool {
        self.0.locked().stopped.insert(turn.to_owned())
    }

    /// Whether `bot`'s running turn answers another bot's request.
    pub fn answering(&self, bot: &str) -> bool {
        matches!(self.0.locked().active.get(bot), Some(Turn::Request))
    }

    /// Whether `bot` has no turn running and its last one answered another bot's request.
    pub(super) fn replied(&self, bot: &str) -> bool {
        self.0.locked().replied.contains(bot)
    }

    /// `bot`'s turn ended (or it was deleted): it can't send more until its next turn.
    pub fn end_turn(&self, bot: &str) {
        let mut state = self.0.locked();
        if matches!(state.active.remove(bot), Some(Turn::Request)) {
            state.replied.insert(bot.to_owned());
        } else {
            state.replied.remove(bot);
        }
        state.stopped.remove(bot);
    }
}

impl RequestState {
    fn at_hop_limit(&self, turn: &str) -> bool {
        matches!(self.active.get(turn), Some(&Turn::Chat(hops)) if hops >= MAX_REQUEST_HOPS)
    }

    fn next_hop(&self, from: &str) -> Result<u8> {
        if self.at_hop_limit(from) {
            bail!(
                "bot request hop limit ({MAX_REQUEST_HOPS}) reached: the user has a Continue button in the chat to start a new chain; tell them where things stand and end your turn"
            )
        }
        match self.active.get(from) {
            None if self.replied.contains(from) => bail!(
                "message_bot works only while your turn runs, and the turn that answered another bot's request is over: its last message has already gone back as the reply, so a later result can't follow it. Next time, wait in the foreground for background work (a subagent, a command) and put its result in that reply"
            ),
            None => bail!("message_bot works only while your turn runs"),
            Some(Turn::Request) => {
                bail!(
                    "message_bot isn't available while answering another bot's request: say what you need in your reply"
                )
            }
            Some(&Turn::Chat(hops)) => Ok(hops + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_chain_rejects_messages_without_reserving_capacity() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Chat(MAX_REQUEST_HOPS));
        let message = requests.reserve_message("a");
        assert!(message.unwrap_err().to_string().contains("hop limit"));
        assert_eq!(requests.0.locked().messages, 0);
        requests.start_turn("a", Turn::Chat(0));
        assert_eq!(requests.reserve_message("a").unwrap(), 1);
    }

    #[test]
    fn last_allowed_handoff_is_admitted() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Chat(MAX_REQUEST_HOPS - 1));
        assert_eq!(requests.reserve_message("a").unwrap(), MAX_REQUEST_HOPS);
    }

    #[test]
    fn a_bot_answering_a_request_cannot_send() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Request);
        assert!(requests.reserve_message("a").unwrap_err().to_string().contains("answering another bot's request"));
        assert_eq!(requests.0.locked().messages, 0);
    }

    #[test]
    fn a_bot_outside_a_turn_cannot_send() {
        let requests = Requests::default();
        assert!(requests.reserve_message("a").unwrap_err().to_string().contains("works only while your turn runs"));
        requests.start_turn("a", Turn::Chat(0));
        requests.end_turn("a");
        let refusal = requests.reserve_message("a").unwrap_err().to_string();
        assert!(!refusal.contains("already gone back as the reply"), "no request was answered: {refusal}");
        requests.start_turn("a", Turn::Request);
        requests.end_turn("a");
        assert!(requests.replied("a"));
        let refusal = requests.reserve_message("a").unwrap_err().to_string();
        assert!(refusal.contains("already gone back as the reply"), "{refusal}");
        requests.start_turn("a", Turn::Chat(0));
        assert!(!requests.replied("a"), "a new turn clears it");
    }

    #[test]
    fn sender_quota_leaves_capacity_for_other_bots() {
        let requests = Requests::default();
        for bot in ["a", "b"] {
            requests.start_turn(bot, Turn::Chat(0));
        }
        for _ in 0..MAX_PENDING_MESSAGES_PER_SENDER {
            requests.reserve_message("a").unwrap();
        }
        let result = requests.reserve_message("a");
        assert!(matches!(result.unwrap_err().downcast_ref(), Some(Full::Sender)));
        assert_eq!(requests.0.locked().messages, MAX_PENDING_MESSAGES_PER_SENDER);
        requests.reserve_message("b").unwrap();
        requests.release_message("a");
        requests.reserve_message("a").unwrap();
        for _ in 0..MAX_PENDING_MESSAGES_PER_SENDER {
            requests.release_message("a");
        }
        requests.release_message("b");
        let state = requests.0.locked();
        assert_eq!(state.messages, 0);
        assert!(state.messages_by_sender.is_empty());
    }

    #[test]
    fn global_capacity_still_bounds_messages_from_multiple_senders() {
        let requests = Requests::default();
        for bot in ["a", "b", "c", "d"] {
            requests.start_turn(bot, Turn::Chat(0));
            for _ in 0..MAX_PENDING_MESSAGES_PER_SENDER {
                requests.reserve_message(bot).unwrap();
            }
        }
        assert_eq!(requests.0.locked().messages, MAX_PENDING_MESSAGES);
        requests.start_turn("e", Turn::Chat(0));
        let result = requests.reserve_message("e");
        assert!(matches!(result.unwrap_err().downcast_ref(), Some(Full::Host)));
        assert!(!requests.0.locked().messages_by_sender.contains_key("e"));
        requests.release_message("a");
        requests.reserve_message("e").unwrap();
        assert_eq!(requests.0.locked().messages, MAX_PENDING_MESSAGES);
    }

    #[test]
    fn concurrent_reservations_cannot_exceed_the_sender_quota() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Chat(0));
        let barrier = std::sync::Barrier::new(MAX_PENDING_MESSAGES);
        let admitted = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..MAX_PENDING_MESSAGES)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        requests.reserve_message("a").is_ok()
                    })
                })
                .collect();
            handles.into_iter().map(|handle| handle.join().unwrap()).filter(|admitted| *admitted).count()
        });
        assert_eq!(admitted, MAX_PENDING_MESSAGES_PER_SENDER);
        assert_eq!(requests.0.locked().messages, admitted);
        for _ in 0..admitted {
            requests.release_message("a");
        }
        assert!(requests.0.locked().messages_by_sender.is_empty());
    }
}
