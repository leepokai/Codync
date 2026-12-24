//! Where each running turn is in its chain of bot work, and what the user is told once of it. Nothing waits on a
//! message, so there is no wait graph: how many of a bot's requests may wait to start is the user's own limit, and a
//! chain without the user pauses near the usage limit (`limit`). Hops are counted, capped only by the recipient's
//! `limits.conversationRounds` (`limit::rounds`).

use crate::LockExt;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// A request refused because its sender has as many waiting to start as its `limits.waitingRequests` allows (the
/// `bot_message_queue_full` event). Only questions that wait for a bot here to start them count (`rounds::ask`).
#[derive(Clone, Copy, Debug)]
pub struct Full(pub usize);

impl std::fmt::Display for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} of your requests already wait for their recipients to start them, your limit in the bot's settings: send more once some start (each one's reply comes back to you as a turn)",
            self.0
        )
    }
}

impl std::error::Error for Full {}

/// A question refused because no turn of its sender counts as running (the `bot_message_turn_lost` event, when one does
/// run).
#[derive(Clone, Copy, Debug)]
pub struct NoTurn;

impl std::fmt::Display for NoTurn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("send_message to a bot works only while your turn runs")
    }
}

impl std::error::Error for NoTurn {}

#[derive(Default)]
pub struct Requests(Mutex<Turns>);

#[derive(Default)]
struct Turns {
    /// Bots in a turn, and the handoffs each is into its chain (0 for the user's own turn).
    active: HashMap<String, u8>,
    /// How far into its chain each bot's last ended turn was: a turn its agent begins by itself goes on from there.
    ended: HashMap<String, u8>,
    /// Turns whose chain already paused (`limit`): the user gets one notice per turn.
    paused: HashSet<String>,
}

impl Requests {
    pub fn start_turn(&self, bot: &str, hops: u8) {
        let mut turns = self.0.locked();
        turns.active.insert(bot.to_owned(), hops);
        turns.paused.remove(bot);
    }

    /// `bot`'s agent began a turn by itself, about what an earlier one left running: it may send like any other, as far
    /// into its chain as the turn before it, which comes back.
    pub fn start_own_turn(&self, bot: &str) -> u8 {
        let hops = self.last_hops(bot);
        self.start_turn(bot, hops);
        hops
    }

    /// How far into its chain `turn`'s last turn that ended was: what that left goes on from there.
    pub(crate) fn last_hops(&self, turn: &str) -> u8 {
        self.0.locked().ended.get(turn).copied().unwrap_or(0)
    }

    /// The handoffs `turn`'s running turn is into its chain (0: the user's own turn).
    pub(crate) fn chain_hops(&self, turn: &str) -> Option<u8> {
        self.0.locked().active.get(turn).copied()
    }

    /// The handoffs a message from `turn`'s running turn is into its chain; refused outside a turn.
    pub(super) fn next_hop(&self, turn: &str) -> Result<u8> {
        let hops = self.chain_hops(turn).ok_or(NoTurn)?;
        Ok(hops.saturating_add(1))
    }

    /// Whether this is the first time `turn`'s running turn paused its chain: the user gets one notice a turn.
    pub(super) fn first_pause(&self, turn: &str) -> bool {
        self.0.locked().paused.insert(turn.to_owned())
    }

    /// `bot`'s turn ended (or it was deleted): it can't send more until its next turn.
    pub fn end_turn(&self, bot: &str) {
        let mut turns = self.0.locked();
        if let Some(hops) = turns.active.remove(bot) {
            turns.ended.insert(bot.to_owned(), hops);
        }
        turns.paused.remove(bot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_chain_goes_on_counting_its_hops() {
        let requests = Requests::default();
        requests.start_turn("a", 40);
        assert_eq!(requests.chain_hops("a"), Some(40));
        assert_eq!(requests.next_hop("a").unwrap(), 41);
        requests.start_turn("a", u8::MAX);
        assert_eq!(requests.next_hop("a").unwrap(), u8::MAX, "the count stops at its top, the chain doesn't");
    }

    #[test]
    fn a_bot_outside_a_turn_cannot_send() {
        let requests = Requests::default();
        assert!(requests.next_hop("a").unwrap_err().to_string().contains("works only while your turn runs"));
        requests.start_turn("a", 0);
        requests.end_turn("a");
        assert!(requests.next_hop("a").is_err());
    }
}
