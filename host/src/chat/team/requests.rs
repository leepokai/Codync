//! Admission and capacity for bot messages, and the hops each one's chain has taken.

use crate::LockExt;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Requests between this computer's bots that wait for their recipients to start them, host-wide.
const MAX_PENDING_MESSAGES: usize = 64;
pub(super) const MAX_PENDING_MESSAGES_PER_SENDER: usize = 16;

/// A hop review keeps a notice, not a document: its peer and excerpt, and the texts a bot explains or answers with.
const MAX_REVIEW_TEXT: usize = 400;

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

/// Nothing waits on a message, so there is no wait graph: capacity bounds what bots can start, and a chain without the
/// user pauses near the usage limit (`limit`). Hops are counted, not capped.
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

/// A hop refused once and put to the user: it is explained, asked about and answered, then denied or approved.
struct Review {
    actor: String,
    hops: u8,
    /// Kept with the review. The notice the lead reads is built by the caller from the same text.
    #[expect(dead_code, reason = "stored with the review; the lead notice is built from the same text")]
    peer: String,
    #[expect(dead_code, reason = "stored with the review; the lead notice is built from the same text")]
    excerpt: String,
    explained: bool,
    asked: bool,
    answered: bool,
    denied: bool,
    approved: bool,
}

impl Review {
    /// The review still takes explain, ask, answer or approve: denial and approval both close it.
    fn open(&self) -> bool {
        !self.denied && !self.approved
    }

    fn live(&self, refusal: u64) -> Result<()> {
        if self.denied {
            bail!("hop review {refusal} was denied: the next user message opens another");
        }
        if self.approved {
            bail!("hop review {refusal} was already approved");
        }
        Ok(())
    }
}

/// An approved hop, waiting for `actor`'s next send, valid only in the generation it was approved in.
struct Permit {
    refusal: u64,
    generation: u64,
}

#[derive(Default)]
pub(super) struct RequestState {
    /// Bots in a turn.
    pub(super) active: HashMap<String, Turn>,
    pub(super) messages: usize,
    pub(super) messages_by_sender: HashMap<String, usize>,
    /// Turns whose chain already paused (`limit`): the user gets one notice per turn.
    paused: HashSet<String>,
    /// Bots whose last turn, now ended, answered another bot's request: that reply already went back (#725).
    replied: HashSet<String>,
    /// Per actor: a user message increments it, and a permit from an older generation is stale.
    generations: HashMap<String, u64>,
    /// Bots on a hop-review turn: `message_bot` is unavailable and the hop-review tools are the way on.
    control: HashSet<String>,
    /// The review each bot opened, by its name: a bot opens one review at a time, and a closed one waits for the user.
    review_by_actor: HashMap<String, u64>,
    /// Refusal ids start at 1: 0 is no review yet.
    next_refusal: u64,
    reviews: HashMap<u64, Review>,
    /// The one approved hop a bot may still send.
    permits: HashMap<String, Permit>,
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
        state.paused.remove(bot);
        state.replied.remove(bot);
    }

    /// The handoffs `turn`'s running turn is into its chain, when it runs in its own chat (0: the user's own turn).
    pub(crate) fn chain_hops(&self, turn: &str) -> Option<u8> {
        match self.0.locked().active.get(turn) {
            Some(&Turn::Chat(hops)) => Some(hops),
            _ => None,
        }
    }

    /// Whether this is the first time `turn`'s running turn paused its chain: the user gets one notice a turn.
    pub(super) fn first_pause(&self, turn: &str) -> bool {
        self.0.locked().paused.insert(turn.to_owned())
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
        state.paused.remove(bot);
        state.control.remove(bot);
    }

    /// The user sent `actor` a message: that actor's review and permit belong to the message before it, and no
    /// control turn survives it. Another actor's permit stays. The running turn is untouched.
    pub fn user_message_started(&self, actor: &str) {
        let mut state = self.0.locked();
        *state.generations.entry(actor.to_owned()).or_default() += 1;
        state.permits.remove(actor);
        state.drop_review(actor);
        state.control.remove(actor);
    }

    /// `bot` is gone (deleted): nothing of its reviews, permits or turns is left behind.
    pub fn forget(&self, bot: &str) {
        let mut state = self.0.locked();
        state.active.remove(bot);
        state.paused.remove(bot);
        state.replied.remove(bot);
        state.control.remove(bot);
        state.drop_review(bot);
    }

    /// Whether `actor`'s running turn is a hop-review turn, where `message_bot` is unavailable.
    pub fn in_control(&self, actor: &str) -> bool {
        self.0.locked().control.contains(actor)
    }

    pub fn control(&self, actor: &str, on: bool) {
        let mut state = self.0.locked();
        if on {
            state.control.insert(actor.to_owned());
        } else {
            state.control.remove(actor);
        }
    }

    /// Opens the review of a refused hop: `None` while the bot's last one is open or closed but unreset by the user.
    /// Refusal ids start at 1.
    pub fn open_review(&self, actor: &str, hops: u8, peer: &str, excerpt: &str) -> Option<u64> {
        let mut state = self.0.locked();
        if state.review_by_actor.contains_key(actor) {
            return None;
        }
        state.next_refusal += 1;
        let refusal = state.next_refusal;
        state.reviews.insert(
            refusal,
            Review {
                actor: actor.to_owned(),
                hops,
                peer: cut(peer),
                excerpt: cut(excerpt),
                explained: false,
                asked: false,
                answered: false,
                denied: false,
                approved: false,
            },
        );
        state.review_by_actor.insert(actor.to_owned(), refusal);
        Some(refusal)
    }

    /// The hop's bot explains itself to the user, once: the text comes back cut to the notice's length.
    pub fn explain(&self, actor: &str, refusal: u64, text: &str) -> Result<String> {
        let mut state = self.0.locked();
        let review = state.owned_review_mut(actor, refusal)?;
        review.live(refusal)?;
        if review.explained {
            bail!("hop review {refusal} was already explained");
        }
        review.explained = true;
        Ok(cut(text))
    }

    /// The user asked about the refused hop, once.
    pub fn ask(&self, refusal: u64) -> Result<()> {
        let mut state = self.0.locked();
        let review = state.reviews.get_mut(&refusal).with_context(|| format!("hop review {refusal} isn't open"))?;
        review.live(refusal)?;
        if review.asked {
            bail!("hop review {refusal} was already asked");
        }
        review.asked = true;
        Ok(())
    }

    /// The hop's bot answers the user's one question, once: the text comes back cut to the notice's length.
    pub fn answer(&self, actor: &str, refusal: u64, text: &str) -> Result<String> {
        let mut state = self.0.locked();
        let review = state.owned_review_mut(actor, refusal)?;
        review.live(refusal)?;
        if !review.asked {
            bail!("hop review {refusal} has nothing to answer: ask first");
        }
        if review.answered {
            bail!("hop review {refusal} was already answered");
        }
        review.answered = true;
        Ok(cut(text))
    }

    /// The user refused the hop: the review takes no more explain, ask, answer or approve until they write again.
    /// The running turn is untouched.
    pub fn deny(&self, refusal: u64) -> Result<()> {
        let mut state = self.0.locked();
        let actor = {
            let review = state.reviews.get_mut(&refusal).with_context(|| format!("hop review {refusal} isn't open"))?;
            review.denied = true;
            review.actor.clone()
        };
        if state.permits.get(&actor).map(|permit| permit.refusal) == Some(refusal) {
            state.permits.remove(&actor);
        }
        Ok(())
    }

    /// The user let the hop through: its hops are snapshotted into one permit for the bot's next send. The running
    /// turn is untouched.
    pub fn approve(&self, refusal: u64) -> Result<u8> {
        let mut state = self.0.locked();
        let (actor, hops) = {
            let review = state.reviews.get_mut(&refusal).with_context(|| format!("hop review {refusal} isn't open"))?;
            review.live(refusal)?;
            review.approved = true;
            (review.actor.clone(), review.hops)
        };
        let generation = state.generations.get(&actor).copied().unwrap_or(0);
        state.permits.insert(actor, Permit { refusal, generation });
        Ok(hops)
    }

    /// Spends `actor`'s permit when this send is the approved one. None when it is stale, missing, or a control turn.
    /// Tests use this to see whether a permit is still there. The send path claims through `claim_approved_send`.
    #[cfg(test)]
    pub fn take_permit(&self, actor: &str) -> Option<u64> {
        let mut state = self.0.locked();
        if state.control.contains(actor) {
            return None;
        }
        let generation = state.generations.get(actor).copied().unwrap_or(0);
        let refusal = match state.permits.get(actor) {
            Some(permit) if permit.generation == generation => permit.refusal,
            _ => return None,
        };
        state.permits.remove(actor);
        Some(refusal)
    }

    /// Spends `turn`'s permit and takes one of `from`'s queue places under one lock.
    /// `Ok(None)` when review is off, the permit is missing or stale, or this is a control turn:
    /// nothing was reserved. `Err` when the turn cannot send or the queue is full: the permit stays.
    pub(super) fn claim_approved_send(&self, from: &str, turn: &str, review_on: bool) -> Result<Option<u64>> {
        let mut state = self.0.locked();
        if !review_on || state.control.contains(turn) {
            return Ok(None);
        }
        let generation = state.generations.get(turn).copied().unwrap_or(0);
        let refusal = match state.permits.get(turn) {
            Some(permit) if permit.generation == generation => permit.refusal,
            _ => return Ok(None),
        };
        state.next_hop(turn)?;
        if state.messages >= MAX_PENDING_MESSAGES {
            return Err(Full::Host.into());
        }
        let count = state.messages_by_sender.entry(from.to_owned()).or_default();
        if *count >= MAX_PENDING_MESSAGES_PER_SENDER {
            return Err(Full::Sender.into());
        }
        *count += 1;
        state.messages += 1;
        state.permits.remove(turn);
        Ok(Some(refusal))
    }

    /// Drops every pending permit. Turning review back on does not bring one back.
    pub fn revoke_permits(&self) {
        self.0.locked().permits.clear();
    }

    /// The brake tripped on the approved retry: the permit is used up and nothing is stamped.
    pub fn spend_permit_unsent(&self, actor: &str) {
        self.0.locked().permits.remove(actor);
    }

    pub fn refusal_open(&self, refusal: u64) -> bool {
        self.0.locked().reviews.get(&refusal).is_some_and(|review| !review.denied)
    }

    pub fn lift_actor(&self, refusal: u64) -> Result<String> {
        self.0.locked().actor_of(refusal)
    }

    /// The hop count snapshotted when the review opened. A wake starts there, not at 0.
    pub fn review_hops(&self, refusal: u64) -> Result<u8> {
        self.0
            .locked()
            .reviews
            .get(&refusal)
            .map(|review| review.hops)
            .with_context(|| format!("hop review {refusal} isn't open"))
    }

    /// A clarification wake failed before the bot heard it: the lead may ask again.
    pub fn abandon_open_ask(&self, actor: &str) {
        let mut state = self.0.locked();
        if let Some(refusal) = state.review_by_actor.get(actor).copied()
            && let Some(review) = state.reviews.get_mut(&refusal)
        {
            review.asked = false;
        }
    }

    pub fn any_review_open(&self) -> bool {
        self.0.locked().reviews.values().any(Review::open)
    }

    /// The lead notice never queued: drop this review so a later send can open another.
    pub fn abort_unsent_notice(&self, actor: &str, refusal: u64) {
        let mut state = self.0.locked();
        if state.review_by_actor.get(actor) == Some(&refusal) {
            state.drop_review(actor);
        }
    }

    /// The explanation never queued: the bot may explain again.
    pub fn abort_unsent_explanation(&self, actor: &str, refusal: u64) {
        if let Some(review) = self.0.locked().reviews.get_mut(&refusal)
            && review.actor == actor
        {
            review.explained = false;
        }
    }

    /// The question never reached the bot: the lead may ask again.
    pub fn abort_unsent_ask(&self, refusal: u64) {
        if let Some(review) = self.0.locked().reviews.get_mut(&refusal) {
            review.asked = false;
        }
    }

    /// The answer never queued: the bot may answer again.
    pub fn abort_unsent_answer(&self, actor: &str, refusal: u64) {
        if let Some(review) = self.0.locked().reviews.get_mut(&refusal)
            && review.actor == actor
        {
            review.answered = false;
        }
    }
}

impl RequestState {
    fn actor_of(&self, refusal: u64) -> Result<String> {
        match self.reviews.get(&refusal) {
            Some(review) => Ok(review.actor.clone()),
            None => bail!("no open hop review for this refusal"),
        }
    }

    fn drop_review(&mut self, actor: &str) {
        if let Some(refusal) = self.review_by_actor.remove(actor) {
            self.reviews.remove(&refusal);
        }
        self.permits.remove(actor);
    }

    fn owned_review_mut(&mut self, actor: &str, refusal: u64) -> Result<&mut Review> {
        match self.reviews.get_mut(&refusal) {
            Some(review) if review.actor == actor => Ok(review),
            _ => bail!("no hop review {refusal} for this bot"),
        }
    }

    fn next_hop(&self, from: &str) -> Result<u8> {
        if self.control.contains(from) {
            bail!("message_bot isn't available on a hop-review turn; use the hop-review tools");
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
            Some(&Turn::Chat(hops)) => Ok(hops.saturating_add(1)),
        }
    }
}

fn cut(text: &str) -> String {
    if text.len() <= MAX_REVIEW_TEXT {
        return text.to_owned();
    }
    let mut end = MAX_REVIEW_TEXT;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_chain_goes_on_counting_its_hops() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Chat(40));
        assert_eq!(requests.chain_hops("a"), Some(40));
        assert_eq!(requests.reserve_message("a").unwrap(), 41);
        requests.start_turn("a", Turn::Chat(u8::MAX));
        assert_eq!(requests.reserve_message("a").unwrap(), u8::MAX, "the count stops at its top, the chain doesn't");
        requests.start_turn("a", Turn::Request);
        assert_eq!(requests.chain_hops("a"), None);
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

    #[test]
    fn an_approval_is_one_permit_and_does_not_zero_the_turn() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "peer", "text").unwrap();
        assert_eq!(requests.approve(refusal).unwrap(), 8);
        assert!(matches!(requests.0.locked().active.get("a"), Some(&Turn::Chat(8))));
        assert_eq!(requests.take_permit("a"), Some(refusal));
        assert_eq!(requests.take_permit("a"), None);
        assert!(matches!(requests.0.locked().active.get("a"), Some(&Turn::Chat(8))));
    }

    #[test]
    fn a_user_message_drops_an_unspent_permit() {
        let requests = Requests::default();
        let refusal = requests.open_review("a", 8, "peer", "text").unwrap();
        requests.approve(refusal).unwrap();
        requests.user_message_started("a");
        assert_eq!(requests.take_permit("a"), None);
        assert!(requests.open_review("a", 8, "peer", "again").is_some());
    }

    #[test]
    fn a_control_turn_cannot_take_the_permit() {
        let requests = Requests::default();
        let refusal = requests.open_review("a", 8, "peer", "text").unwrap();
        requests.approve(refusal).unwrap();
        requests.control("a", true);
        assert_eq!(requests.take_permit("a"), None);
        requests.control("a", false);
        assert_eq!(requests.take_permit("a"), Some(refusal));
    }

    #[test]
    fn a_second_review_waits_until_the_user_messages() {
        let requests = Requests::default();
        let first = requests.open_review("a", 8, "peer", "text").unwrap();
        assert!(requests.open_review("a", 8, "peer", "more").is_none());
        requests.deny(first).unwrap();
        assert!(requests.open_review("a", 8, "peer", "more").is_none());
        requests.user_message_started("a");
        assert!(requests.open_review("a", 8, "peer", "more").is_some());
    }

    #[test]
    fn forget_leaves_no_review() {
        let requests = Requests::default();
        requests.open_review("a", 8, "peer", "text").unwrap();
        requests.forget("a");
        assert!(!requests.any_review_open());
        assert!(requests.open_review("a", 8, "peer", "text").is_some());
    }

    #[test]
    fn a_full_sender_queue_keeps_the_approval() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "peer", "text").unwrap();
        requests.approve(refusal).unwrap();
        for _ in 0..MAX_PENDING_MESSAGES_PER_SENDER {
            requests.reserve_message("a").unwrap();
        }
        let error = requests.claim_approved_send("a", "a", true).unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(Full::Sender)));
        assert_eq!(requests.0.locked().messages, MAX_PENDING_MESSAGES_PER_SENDER);
        requests.release_message("a");
        assert_eq!(requests.claim_approved_send("a", "a", true).unwrap(), Some(refusal));
        assert_eq!(requests.0.locked().messages, MAX_PENDING_MESSAGES_PER_SENDER);
        assert_eq!(requests.claim_approved_send("a", "a", true).unwrap(), None);
    }

    #[test]
    fn a_full_host_queue_keeps_the_approval() {
        let requests = Requests::default();
        for bot in ["a", "b", "c", "d"] {
            requests.start_turn(bot, Turn::Chat(0));
            for _ in 0..MAX_PENDING_MESSAGES_PER_SENDER {
                requests.reserve_message(bot).unwrap();
            }
        }
        requests.start_turn("e", Turn::Chat(8));
        let refusal = requests.open_review("e", 8, "peer", "text").unwrap();
        requests.approve(refusal).unwrap();
        let error = requests.claim_approved_send("e", "e", true).unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(Full::Host)));
        requests.release_message("a");
        assert_eq!(requests.claim_approved_send("e", "e", true).unwrap(), Some(refusal));
        assert_eq!(requests.0.locked().messages, MAX_PENDING_MESSAGES);
        assert_eq!(requests.claim_approved_send("e", "e", true).unwrap(), None);
    }

    #[test]
    fn a_turn_that_cannot_send_keeps_the_approval() {
        let requests = Requests::default();
        let refusal = requests.open_review("a", 8, "peer", "text").unwrap();
        requests.approve(refusal).unwrap();
        let error = requests.claim_approved_send("a", "a", true).unwrap_err();
        assert!(error.to_string().contains("works only while your turn runs"), "{error}");
        assert_eq!(requests.0.locked().messages, 0);
        requests.start_turn("a", Turn::Chat(8));
        assert_eq!(requests.claim_approved_send("a", "a", true).unwrap(), Some(refusal));
    }

    #[test]
    fn review_off_does_not_spend_a_permit() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "peer", "text").unwrap();
        requests.approve(refusal).unwrap();
        assert_eq!(requests.claim_approved_send("a", "a", false).unwrap(), None);
        assert_eq!(requests.0.locked().messages, 0);
        assert_eq!(requests.take_permit("a"), Some(refusal));
    }

    #[test]
    fn revoking_permits_drops_them() {
        let requests = Requests::default();
        let refusal = requests.open_review("a", 8, "peer", "text").unwrap();
        requests.approve(refusal).unwrap();
        requests.revoke_permits();
        assert_eq!(requests.take_permit("a"), None);
    }
}
