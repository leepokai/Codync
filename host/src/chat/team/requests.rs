//! Admission and capacity for bot messages, and the hops each one's chain has taken.

use super::{Back, BotRequest, Starting};
use crate::LockExt;
use crate::analytics::{self, Event};
use anyhow::{Result, bail};
use codync_network::Access;
use serde_json::Map;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// A request refused because its sender has as many waiting to start as its `limits.waitingRequests` allows (the
/// `bot_message_queue_full` event). Only requests that wait to start count: a recipient taking one gives its place
/// back (`MessageLifetime::start`).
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

/// Nothing waits on a message, so there is no wait graph: capacity bounds what bots can start, and a chain without the
/// user pauses near the usage limit (`limit`). Hops are counted, capped only by the sender's `limits.botRounds`.
#[derive(Default)]
pub struct Requests(pub(super) Mutex<RequestState>);

#[derive(Default)]
pub(super) struct RequestState {
    /// Bots in a turn, and the handoffs each is into its chain (0 for the user's own turn).
    pub(super) active: HashMap<String, u8>,
    pub(super) messages: usize,
    pub(super) messages_by_sender: HashMap<String, usize>,
    /// Turns whose chain already paused (`limit`): the user gets one notice per turn.
    paused: HashSet<String>,
    /// The requests this computer's bots were asked and haven't answered, oldest first.
    open: Vec<(BotRequest, bool)>,
}

/// An open request, as the bot asked it sees it.
pub(super) struct Open {
    pub id: String,
    pub conversation: String,
    /// The bot has taken it up.
    pub started: bool,
}

/// A request whose turn is admitted to run: what it is asked, its sender's ceiling, the chain's hops, and the pause
/// generation its admission compared.
pub struct Begun {
    pub prompt: String,
    pub access: Access,
    pub hops: u8,
    /// The recipient's pause generation when the request was made. Its room turn keeps it (the queue stamps the turn
    /// with it), so a pause and a resume that both finish before that turn starts still refuse the request.
    pub pause_epoch: u64,
}

impl Requests {
    #[cfg(test)]
    pub(super) fn reserve_message(&self, from: &str, cap: Option<usize>) -> Result<u8> {
        self.reserve_message_in(from, from, cap)
    }

    /// Takes one of `from`'s places for a message it sends from `turn`'s running turn: its own, or that of a thread of
    /// its that acts as it, past none of `cap` (the sender's `limits.waitingRequests`, when on). The chain's hops so
    /// far are that turn's.
    pub(super) fn reserve_message_in(&self, from: &str, turn: &str, cap: Option<usize>) -> Result<u8> {
        let mut state = self.0.locked();
        let hops = state.next_hop(turn)?;
        let count = state.messages_by_sender.entry(from.to_owned()).or_default();
        if let Some(cap) = cap.filter(|cap| *count >= *cap) {
            return Err(Full(cap).into());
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

    /// Keeps `request` open until it is answered. `started`: its bot already took it up.
    pub(super) fn push(&self, request: BotRequest, started: bool) {
        self.0.locked().open.push((request, started));
    }

    /// The open requests `bot` was asked, oldest first.
    pub(super) fn open_for(&self, bot: &str) -> Vec<Open> {
        let state = self.0.locked();
        state
            .open
            .iter()
            .filter(|(r, _)| r.member() == bot)
            .map(|(r, started)| Open {
                id: r.lifetime.request_id.clone(),
                conversation: r.conversation.clone(),
                started: *started,
            })
            .collect()
    }

    /// Request `id`'s turn is about to run: what it is asked, its sender's ceiling, the chain's hops and the pause
    /// generation it is admitted under. None once it ended, once a pause since it was made refused it (a paused bot
    /// answers nothing, and a resume that reached this room turn first does not retract the request's own moment:
    /// `pause_epoch`, which the caller carries onto the turn's admission), or once the user stopped it while it
    /// started: its turn mustn't run.
    pub fn begin(&self, hub: &crate::hub::Hub, id: &str) -> Option<Begun> {
        // A pause since the request was made refuses it before it is marked, so no started notice is written and its
        // sender's place goes back with it.
        let (member, pause_epoch) = {
            let state = self.0.locked();
            let (request, _) = state.open.iter().find(|(r, _)| r.lifetime.request_id == id)?;
            (request.member().to_owned(), request.pause_epoch)
        };
        if hub.paused(&member) || hub.pause.epoch(&member) != pause_epoch {
            self.take(id)?.fail(&super::no_reply::not_started("this bot is paused"));
            return None;
        }
        let (starting, asked) = self.mark_started(id)?;
        let (prompt, access, hops, pause_epoch) = self.taken_up(id, starting, asked)?;
        Some(Begun { prompt, access, hops, pause_epoch })
    }

    /// Tells the others request `id` was taken up (`starting`), then hands back what it asks, unless a Stop ended it
    /// since it was marked.
    pub(super) fn taken_up(
        &self,
        id: &str,
        starting: Starting,
        asked: (String, Access, u8, u64),
    ) -> Option<(String, Access, u8, u64)> {
        let hub = starting.hub.clone();
        starting.apply();
        if self.is_open(id) {
            return Some(asked);
        }
        analytics::capture(&hub, Event::BotRequestStoppedStarting, Map::new());
        None
    }

    /// Marks request `id` taken up. It stays among the open requests meanwhile, so a Stop finds and cancels it; what
    /// starting tells the others runs after this lock is let go (`Starting::apply`).
    pub(super) fn mark_started(&self, id: &str) -> Option<(Starting, (String, Access, u8, u64))> {
        let mut state = self.0.locked();
        let (request, started) = state.open.iter_mut().find(|(r, _)| r.lifetime.request_id == id)?;
        *started = true;
        let asked = (request.lead.clone(), request.access, request.lifetime.hops, request.pause_epoch);
        Some((request.lifetime.mark_started(), asked))
    }

    /// Whether request `id` still waits for its answer.
    pub fn is_open(&self, id: &str) -> bool {
        self.0.locked().open.iter().any(|(r, _)| r.lifetime.request_id == id)
    }

    /// Request `id`, taken out: the caller ends it.
    pub fn take(&self, id: &str) -> Option<BotRequest> {
        let mut state = self.0.locked();
        let at = state.open.iter().position(|(r, _)| r.lifetime.request_id == id)?;
        Some(state.open.remove(at).0)
    }

    /// The requests `wanted` picks, taken out: the caller ends them, or drops them to cancel.
    pub(super) fn take_all(&self, wanted: impl Fn(&BotRequest) -> bool) -> Vec<BotRequest> {
        let mut state = self.0.locked();
        let (taken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut state.open).into_iter().partition(|(r, _)| wanted(r));
        state.open = kept;
        taken.into_iter().map(|(r, _)| r).collect()
    }

    /// Whether a request `bot` sent from `conversation` to a bot here is still open.
    pub(super) fn sent_from(&self, bot: &str, conversation: &str) -> bool {
        self.0.locked().open.iter().any(|(r, _)| {
            matches!(&r.lifetime.back, Back::Local { sender, origin, .. } if sender == bot && origin.as_deref() == Some(conversation))
        })
    }

    pub fn start_turn(&self, bot: &str, hops: u8) {
        let mut state = self.0.locked();
        state.active.insert(bot.to_owned(), hops);
        state.paused.remove(bot);
    }

    /// The handoffs `turn`'s running turn is into its chain (0: the user's own turn).
    pub(crate) fn chain_hops(&self, turn: &str) -> Option<u8> {
        self.0.locked().active.get(turn).copied()
    }

    /// Whether this is the first time `turn`'s running turn paused its chain: the user gets one notice a turn.
    pub(super) fn first_pause(&self, turn: &str) -> bool {
        self.0.locked().paused.insert(turn.to_owned())
    }

    /// `bot`'s turn ended (or it was deleted): it can't send more until its next turn.
    pub fn end_turn(&self, bot: &str) {
        let mut state = self.0.locked();
        state.active.remove(bot);
        state.paused.remove(bot);
    }
}

impl RequestState {
    fn next_hop(&self, from: &str) -> Result<u8> {
        match self.active.get(from) {
            None => bail!("message_bot works only while your turn runs"),
            Some(hops) => Ok(hops.saturating_add(1)),
        }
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
        assert_eq!(requests.reserve_message("a", None).unwrap(), 41);
        requests.start_turn("a", u8::MAX);
        assert_eq!(
            requests.reserve_message("a", None).unwrap(),
            u8::MAX,
            "the count stops at its top, the chain doesn't"
        );
    }

    #[test]
    fn a_bot_outside_a_turn_cannot_send() {
        let requests = Requests::default();
        assert!(
            requests.reserve_message("a", None).unwrap_err().to_string().contains("works only while your turn runs")
        );
        requests.start_turn("a", 0);
        requests.end_turn("a");
        assert!(requests.reserve_message("a", None).is_err());
    }

    const CAP: Option<usize> = Some(16);

    #[test]
    fn sender_quota_leaves_capacity_for_other_bots() {
        let requests = Requests::default();
        for bot in ["a", "b"] {
            requests.start_turn(bot, 0);
        }
        for _ in 0..16 {
            requests.reserve_message("a", CAP).unwrap();
        }
        let result = requests.reserve_message("a", CAP);
        assert!(matches!(result.unwrap_err().downcast_ref(), Some(Full(16))));
        assert_eq!(requests.0.locked().messages, 16);
        requests.reserve_message("a", None).unwrap();
        requests.release_message("a");
        requests.reserve_message("b", CAP).unwrap();
        requests.release_message("a");
        requests.reserve_message("a", CAP).unwrap();
        for _ in 0..16 {
            requests.release_message("a");
        }
        requests.release_message("b");
        let state = requests.0.locked();
        assert_eq!(state.messages, 0);
        assert!(state.messages_by_sender.is_empty());
    }

    #[test]
    fn concurrent_reservations_cannot_exceed_the_sender_quota() {
        let requests = Requests::default();
        requests.start_turn("a", 0);
        let barrier = std::sync::Barrier::new(64);
        let admitted = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..64)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        requests.reserve_message("a", CAP).is_ok()
                    })
                })
                .collect();
            handles.into_iter().map(|handle| handle.join().unwrap()).filter(|admitted| *admitted).count()
        });
        assert_eq!(admitted, 16);
        assert_eq!(requests.0.locked().messages, admitted);
        for _ in 0..admitted {
            requests.release_message("a");
        }
        assert!(requests.0.locked().messages_by_sender.is_empty());
    }
}
