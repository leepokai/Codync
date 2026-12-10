//! Admission and capacity for bot messages, and the hops each one's chain has taken.

use crate::LockExt;
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// How much of a hop review's explanation or answer the notice keeps, and of the refused letter the lead is shown.
/// The approval is the SHA-256 of exactly these bytes, so what the lead approves is what the retry is checked against.
const MAX_REVIEW_TEXT: usize = 400;

/// The refused text as the lead sees it: its first `MAX_REVIEW_TEXT` bytes, cut on a character boundary. The review's
/// approval digest uses this, not the whole body, so a lead never approves bytes it wasn't shown.
pub(super) fn review_excerpt(message: &str) -> String {
    cut(message)
}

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
    /// The address the refused letter was for, and the digest of its whole body.
    destination: String,
    body: [u8; 32],
    explained: bool,
    asked: bool,
    answered: bool,
    denied: bool,
    approved: bool,
    /// The review epoch this approval was made in. Turning review off starts a new epoch, so an approval made
    /// before that is void even if the switch is on again by the time its unsent letter is restored.
    approved_epoch: u64,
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

/// An approved hop, waiting for `actor`'s next send, valid only in the generation it was approved in,
/// and only for the letter that was refused.
struct Permit {
    refusal: u64,
    generation: u64,
    /// The other computer's address, as `remote::message` names it.
    destination: String,
    /// SHA-256 of the complete message that was refused.
    body: [u8; 32],
}

fn letter_digest(body: &str) -> [u8; 32] {
    Sha256::digest(body.as_bytes()).into()
}

/// What `claim_approved_send` did with the permit. A mismatch or a missing permit leaves it where it was.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Claimed {
    /// Review is off, there is no current permit, or this is a control turn.
    None,
    /// A permit is waiting, and this letter is not the one that was refused.
    OtherLetter,
    /// The permit was spent and one queue place was taken.
    Ready(u64),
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
    /// Whether hop review is on (`Hub::set_hop_review`). Kept here, under the same lock as the permits, so a send
    /// samples the switch and takes its permit as one step: a toggle can't land between the two.
    review: bool,
    /// Starts a new epoch each time review is turned off. An approval stamped with an older epoch is void: the
    /// user switched review off after making it, and turning review back on must not revive it.
    review_epoch: u64,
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
        // Ended once more (a thread's turn ends with its turn and again with its task): what it answered stays.
        // ponytail: an ended request thread's id stays until the host restarts; drop it with the thread if that grows.
        match state.active.remove(bot) {
            Some(Turn::Request) => {
                state.replied.insert(bot.to_owned());
            }
            Some(Turn::Chat(_)) => {
                state.replied.remove(bot);
            }
            None => {}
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
    /// Refusal ids start at 1. The production path uses `open_review_if_on`; this is for tests that drive the state
    /// directly without the switch.
    #[cfg(test)]
    pub fn open_review(&self, actor: &str, hops: u8, message: &str, destination: &str) -> Option<u64> {
        self.open_review_locked(actor, hops, message, destination, false)
    }

    /// Opens the review only while review is on, sampled under this lock: a toggle-off can't land between a caller's
    /// check of `review_on` and the review opening.
    pub fn open_review_if_on(&self, actor: &str, hops: u8, message: &str, destination: &str) -> Option<u64> {
        self.open_review_locked(actor, hops, message, destination, true)
    }

    fn open_review_locked(
        &self,
        actor: &str,
        hops: u8,
        message: &str,
        destination: &str,
        only_if_on: bool,
    ) -> Option<u64> {
        let mut state = self.0.locked();
        if (only_if_on && !state.review) || state.review_by_actor.contains_key(actor) {
            return None;
        }
        state.next_refusal += 1;
        let refusal = state.next_refusal;
        state.reviews.insert(
            refusal,
            Review {
                actor: actor.to_owned(),
                hops,
                destination: destination.to_owned(),
                // The excerpt the lead is shown, not the whole body: the approval matches what was read.
                body: letter_digest(&review_excerpt(message)),
                explained: false,
                asked: false,
                answered: false,
                denied: false,
                approved: false,
                approved_epoch: 0,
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

    #[cfg(test)]
    pub(crate) fn approve(&self, refusal: u64) -> Result<u8> {
        let epoch = self.enabled_review_epoch().context("hop review is off on this computer")?;
        self.approve_in_epoch(epoch, refusal)
    }

    /// The epoch of an enabled review switch when the tool call starts.
    pub(super) fn enabled_review_epoch(&self) -> Option<u64> {
        let state = self.0.locked();
        state.review.then_some(state.review_epoch)
    }

    /// Grants one permit while the epoch captured at tool admission is still enabled.
    pub(super) fn approve_in_epoch(&self, epoch: u64, refusal: u64) -> Result<u8> {
        self.0.locked().approve_refusal(refusal, epoch)
    }

    /// Whether hop review is on. Read under the request lock, so a send sees the switch and the permit together.
    pub fn review_on(&self) -> bool {
        self.0.locked().review
    }

    /// Turns hop review on or off. Turning it off drops every pending permit and opens the reviews those permits
    /// closed, in one step under the request lock: the switch a send samples and what it may spend change together.
    pub fn set_review_on(&self, on: bool) {
        let mut state = self.0.locked();
        state.review = on;
        if !on {
            state.review_epoch += 1;
            state.clear_permits();
        }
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
    /// `cap` is the sender's `limits.waitingRequests` while that Limits switch is on, and none while it is off.
    /// `Claimed::None` when review is off, the permit is missing or stale, or this is a control turn.
    /// `Claimed::OtherLetter` when a permit is waiting for a different destination or body: it stays.
    /// `Err` when the turn cannot send or that limit is full: the permit stays.
    pub(super) fn claim_approved_send(
        &self,
        from: &str,
        turn: &str,
        cap: Option<usize>,
        destination: &str,
        message: &str,
    ) -> Result<Claimed> {
        let mut state = self.0.locked();
        if !state.review || state.control.contains(turn) {
            return Ok(Claimed::None);
        }
        let generation = state.generations.get(turn).copied().unwrap_or(0);
        let letter = letter_digest(&review_excerpt(message));
        let (refusal, same_letter) = match state.permits.get(turn) {
            Some(permit) if permit.generation == generation => {
                (permit.refusal, permit.destination == destination && permit.body == letter)
            }
            _ => return Ok(Claimed::None),
        };
        if !same_letter {
            return Ok(Claimed::OtherLetter);
        }
        state.next_hop(turn)?;
        let count = state.messages_by_sender.entry(from.to_owned()).or_default();
        if let Some(cap) = cap.filter(|cap| *count >= *cap) {
            return Err(Full(cap).into());
        }
        *count += 1;
        state.messages += 1;
        state.permits.remove(turn);
        Ok(Claimed::Ready(refusal))
    }

    /// Drops the unspent permit for this refusal and no other, and opens that review again, so an approval that never
    /// reached its bot doesn't strand the chain on `approved = true`. A dropped approval wake uses this. Answers
    /// whether it had that permit.
    pub fn revoke_matching_permit(&self, refusal: u64) -> bool {
        let mut state = self.0.locked();
        let Some(actor) = state.reviews.get(&refusal).map(|review| review.actor.clone()) else { return false };
        if state.permits.get(&actor).is_none_or(|permit| permit.refusal != refusal) {
            return false;
        }
        state.permits.remove(&actor);
        if let Some(review) = state.reviews.get_mut(&refusal) {
            review.approved = false;
        }
        true
    }

    /// The refusal `actor`'s current permit is for, when it has one that isn't stale.
    pub fn current_permit(&self, actor: &str) -> Result<u64> {
        let state = self.0.locked();
        let generation = state.generations.get(actor).copied().unwrap_or(0);
        match state.permits.get(actor) {
            Some(permit) if permit.generation == generation => Ok(permit.refusal),
            _ => bail!("no hop approval is waiting for this bot"),
        }
    }

    /// Puts `turn`'s permit back when an approved letter's notice could not be saved and nothing was handed to the
    /// network. The review stays approved, so the same letter can be claimed again. The queue place is not touched:
    /// the send's guard gives that back. A permit already present, or a review that is not this refusal still
    /// approved for this turn, or a review the user has since denied, is left alone. Calling this after a letter may have gone would allow a second hop-1
    /// send. Only the save failure before `node.send` does.
    pub(super) fn restore_unsent_permit(&self, turn: &str, refusal: u64) -> bool {
        let mut state = self.0.locked();
        if state.permits.contains_key(turn) {
            return false;
        }
        let (destination, body, approved_epoch) = match state.reviews.get(&refusal) {
            // A denial after the permit was spent leaves `approved` set. Putting the permit back
            // would let the same letter go out after the user had refused it.
            Some(review) if review.actor == turn && review.approved && !review.denied => {
                (review.destination.clone(), review.body, review.approved_epoch)
            }
            _ => return false,
        };
        let generation = state.generations.get(turn).copied().unwrap_or(0);
        if !state.review || approved_epoch != state.review_epoch {
            // Review was turned off while the notice was being saved (and may be on again by now). Its permit
            // was already spent, so `clear_permits` could not see it; giving it back would revive an approval
            // the user switched off. Reopen the review instead, so a fresh decision is needed.
            if let Some(review) = state.reviews.get_mut(&refusal) {
                review.approved = false;
            }
            return false;
        }
        state.permits.insert(turn.to_owned(), Permit { refusal, generation, destination, body });
        true
    }

    /// Rolls back a hop-review wake that never reached its bot: an approval wake gives back its permit and opens its
    /// review; a clarification wake lets the lead ask again. One refusal only. An approval whose permit was already
    /// spent has nothing to give back and its review stays as it is: reopening it would let the lead approve a second
    /// hop-1 send for a letter that already went.
    pub fn roll_back_unstarted(&self, refusal: u64, control: bool) {
        if control {
            self.abort_unsent_ask(refusal);
        } else {
            self.revoke_matching_permit(refusal);
        }
    }

    /// The refusal `actor`'s open review was opened as, for tests and diagnostics.
    #[cfg(test)]
    pub fn refusal_for(&self, actor: &str) -> Option<u64> {
        self.0.locked().review_by_actor.get(actor).copied()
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

    /// Drops every permit and opens the reviews those approvals closed: an approval with no permit left would
    /// otherwise strand its chain on `approved = true` with nothing to spend. Only the reviews a dropped permit
    /// belonged to: one whose letter already went has no permit to give back, and reopening it would let the lead
    /// approve a second hop-1 send for it.
    fn clear_permits(&mut self) {
        let closed: Vec<u64> = self.permits.values().map(|permit| permit.refusal).collect();
        self.permits.clear();
        for refusal in closed {
            if let Some(review) = self.reviews.get_mut(&refusal) {
                review.approved = false;
            }
        }
    }

    fn owned_review_mut(&mut self, actor: &str, refusal: u64) -> Result<&mut Review> {
        match self.reviews.get_mut(&refusal) {
            Some(review) if review.actor == actor => Ok(review),
            _ => bail!("no hop review {refusal} for this bot"),
        }
    }

    /// Grants the approval with the final state check and the permit write in one lock hold, so no toggle
    /// can land between them. A switch that is off, or an epoch that has since been switched off and on,
    /// refuses the grant and leaves the review exactly as it was: still open, for a fresh approval.
    fn approve_refusal(&mut self, refusal: u64, epoch: u64) -> Result<u8> {
        if !self.review {
            bail!("hop review is off: refusal {refusal} can be approved once it is on again");
        }
        if epoch != self.review_epoch {
            bail!("review was turned off and on since refusal {refusal} came up: approve it again");
        }
        let (actor, hops, destination, body) = {
            let review = self.reviews.get_mut(&refusal).with_context(|| format!("hop review {refusal} isn't open"))?;
            review.live(refusal)?;
            review.approved = true;
            review.approved_epoch = epoch;
            (review.actor.clone(), review.hops, review.destination.clone(), review.body)
        };
        let generation = self.generations.get(&actor).copied().unwrap_or(0);
        self.permits.insert(actor, Permit { refusal, generation, destination, body });
        Ok(hops)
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
        assert_eq!(requests.reserve_message("a", None).unwrap(), 41);
        requests.start_turn("a", Turn::Chat(u8::MAX));
        assert_eq!(
            requests.reserve_message("a", None).unwrap(),
            u8::MAX,
            "the count stops at its top, the chain doesn't"
        );
        requests.start_turn("a", Turn::Request);
        assert_eq!(requests.chain_hops("a"), None);
    }

    #[test]
    fn a_bot_answering_a_request_cannot_send() {
        let requests = Requests::default();
        requests.start_turn("a", Turn::Request);
        assert!(
            requests.reserve_message("a", None).unwrap_err().to_string().contains("answering another bot's request")
        );
        assert_eq!(requests.0.locked().messages, 0);
    }

    #[test]
    fn a_bot_outside_a_turn_cannot_send() {
        let requests = Requests::default();
        assert!(
            requests.reserve_message("a", None).unwrap_err().to_string().contains("works only while your turn runs")
        );
        requests.start_turn("a", Turn::Chat(0));
        requests.end_turn("a");
        let refusal = requests.reserve_message("a", None).unwrap_err().to_string();
        assert!(!refusal.contains("already gone back as the reply"), "no request was answered: {refusal}");
        requests.start_turn("a", Turn::Request);
        requests.end_turn("a");
        assert!(requests.replied("a"));
        let refusal = requests.reserve_message("a", None).unwrap_err().to_string();
        assert!(refusal.contains("already gone back as the reply"), "{refusal}");
        requests.start_turn("a", Turn::Chat(0));
        assert!(!requests.replied("a"), "a new turn clears it");
    }

    const CAP: Option<usize> = Some(16);

    #[test]
    fn sender_quota_leaves_capacity_for_other_bots() {
        let requests = Requests::default();
        for bot in ["a", "b"] {
            requests.start_turn(bot, Turn::Chat(0));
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
        requests.start_turn("a", Turn::Chat(0));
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

    #[test]
    fn an_approval_is_one_permit_and_does_not_zero_the_turn() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        assert_eq!(requests.approve(refusal).unwrap(), 8);
        assert!(matches!(requests.0.locked().active.get("a"), Some(&Turn::Chat(8))));
        assert_eq!(requests.take_permit("a"), Some(refusal));
        assert_eq!(requests.take_permit("a"), None);
        assert!(matches!(requests.0.locked().active.get("a"), Some(&Turn::Chat(8))));
    }

    #[test]
    fn a_user_message_drops_an_unspent_permit() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        requests.user_message_started("a");
        assert_eq!(requests.take_permit("a"), None);
        assert!(requests.open_review("a", 8, "again", "to").is_some());
    }

    #[test]
    fn a_control_turn_cannot_take_the_permit() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        requests.control("a", true);
        assert_eq!(requests.take_permit("a"), None);
        requests.control("a", false);
        assert_eq!(requests.take_permit("a"), Some(refusal));
    }

    #[test]
    fn a_second_review_waits_until_the_user_messages() {
        let requests = Requests::default();
        let first = requests.open_review("a", 8, "text", "to").unwrap();
        assert!(requests.open_review("a", 8, "more", "to").is_none());
        requests.deny(first).unwrap();
        assert!(requests.open_review("a", 8, "more", "to").is_none());
        requests.user_message_started("a");
        assert!(requests.open_review("a", 8, "more", "to").is_some());
    }

    #[test]
    fn forget_leaves_no_review() {
        let requests = Requests::default();
        requests.open_review("a", 8, "text", "to").unwrap();
        requests.forget("a");
        assert!(!requests.any_review_open());
        assert!(requests.open_review("a", 8, "text", "to").is_some());
    }

    #[test]
    fn a_full_sender_queue_keeps_the_approval() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        for _ in 0..4 {
            requests.reserve_message("a", Some(4)).unwrap();
        }
        let error = requests.claim_approved_send("a", "a", Some(4), "to", "text").unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(Full(4))));
        assert_eq!(requests.0.locked().messages, 4);
        requests.release_message("a");
        assert_eq!(requests.claim_approved_send("a", "a", Some(4), "to", "text").unwrap(), Claimed::Ready(refusal));
        assert_eq!(requests.0.locked().messages, 4);
        assert_eq!(requests.claim_approved_send("a", "a", Some(4), "to", "text").unwrap(), Claimed::None);
    }

    #[test]
    fn an_approved_send_has_no_host_wide_cap() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        for _ in 0..64 {
            requests.reserve_message("a", None).unwrap();
        }
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::Ready(refusal));
        assert_eq!(requests.0.locked().messages, 65);
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::None);
    }

    #[test]
    fn a_turn_that_cannot_send_keeps_the_approval() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        let error = requests.claim_approved_send("a", "a", None, "to", "text").unwrap_err();
        assert!(error.to_string().contains("works only while your turn runs"), "{error}");
        assert_eq!(requests.0.locked().messages, 0);
        requests.start_turn("a", Turn::Chat(8));
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::Ready(refusal));
    }

    #[test]
    fn review_off_does_not_spend_a_permit() {
        let requests = Requests::default();
        assert!(!requests.review_on(), "review is off unless the switch says otherwise");
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        // Keep the matching permit in place to test the claim's switch check independently of toggle cleanup.
        requests.0.locked().review = false;
        assert_eq!(requests.claim_approved_send("a", "a", Some(4), "to", "text").unwrap(), Claimed::None);
        assert_eq!(requests.0.locked().messages, 0);
        assert_eq!(requests.take_permit("a"), Some(refusal));
    }

    #[test]
    fn revoking_permits_drops_them() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        requests.set_review_on(false);
        assert_eq!(requests.take_permit("a"), None);
    }

    /// An approval cannot land while the switch is off: the grant samples the switch under the request
    /// lock, in the same hold that writes the permit, so a review turned off before the approval arrives
    /// is refused without being closed and writes no permit. The review stays as it was, for a fresh
    /// approval once review is on again.
    #[test]
    fn a_review_turned_off_before_the_grant_is_not_approved() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let epoch = requests.enabled_review_epoch().unwrap();
        requests.set_review_on(false);
        assert_eq!(requests.enabled_review_epoch(), None);
        let refused = requests.approve_in_epoch(epoch, refusal).unwrap_err().to_string();
        assert!(refused.contains("hop review is off"), "{refused}");
        assert!(requests.explain("a", refusal, "why").is_ok(), "the review is as it was");
        assert_eq!(requests.take_permit("a"), None, "no permit was written");
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::None);
        assert_eq!(requests.0.locked().messages, 0);
    }

    /// An approval that began in an earlier enabled epoch is void even with the switch back on: turning
    /// review off starts a new epoch, and the grant holds only while the one the flow sampled is still
    /// current. The refusal is left as it was, still open, for a fresh approval in the new epoch.
    #[test]
    fn a_review_turned_off_and_on_before_the_grant_is_void() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let epoch = requests.enabled_review_epoch().unwrap();
        requests.set_review_on(false);
        requests.set_review_on(true);
        let stale = requests.approve_in_epoch(epoch, refusal).unwrap_err().to_string();
        assert!(stale.contains("approve it again"), "{stale}");
        assert!(requests.explain("a", refusal, "why").is_ok(), "the stale approval closed nothing");
        assert_eq!(requests.take_permit("a"), None, "no permit was written for the old epoch");
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::None);
    }

    /// A fresh approval in the epoch review is on in still grants and spends: one permit for the refused
    /// letter, then the chain is back to refusing a second send.
    #[test]
    fn a_fresh_approval_after_review_is_on_again_spends_its_letter() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let old = requests.enabled_review_epoch().unwrap();
        requests.set_review_on(false);
        requests.set_review_on(true);
        assert!(requests.approve_in_epoch(old, refusal).is_err());
        let fresh = requests.enabled_review_epoch().unwrap();
        assert_eq!(requests.approve_in_epoch(fresh, refusal).unwrap(), 8);
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::Ready(refusal));
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::None);
        assert_eq!(requests.0.locked().messages, 1);
    }

    /// Fix A: an approval whose wake never reached its bot must not leave the review closed as approved, or the
    /// chain has no way back on (the lead's tools all refuse a review that is already approved, and no permit exists
    /// to spend).
    #[test]
    fn a_revoked_approval_opens_its_review_again() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        assert!(requests.explain("a", refusal, "why").is_err(), "an approved review takes nothing more");

        requests.revoke_matching_permit(refusal);
        assert!(requests.explain("a", refusal, "why").is_ok(), "the review is open again");
        assert_eq!(requests.take_permit("a"), None, "and no permit was left behind");
    }

    #[test]
    fn a_paused_clarification_wake_clears_its_ask() {
        let requests = Requests::default();
        let refusal = requests.open_review("lead", 8, "text", "to").unwrap();
        requests.ask(refusal).unwrap();
        assert!(requests.ask(refusal).is_err(), "an outstanding clarification occupies the question slot");
        requests.roll_back_unstarted(refusal, true);
        requests.ask(refusal).expect("rollback must release the same question slot");
    }

    /// Fix A, by refusal: one refusal's rollback must not open a later review of the same bot.
    #[test]
    fn a_rollback_by_refusal_leaves_another_review_of_the_same_bot_closed() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let first = requests.open_review("a", 8, "one", "to").unwrap();
        requests.approve(first).unwrap();
        requests.user_message_started("a");
        let second = requests.open_review("a", 8, "two", "to").unwrap();
        requests.approve(second).unwrap();

        // A dropped wake for the first refusal arrives late: it spends nothing, and must not reopen the second.
        requests.roll_back_unstarted(first, false);
        assert_eq!(requests.take_permit("a"), Some(second), "the second approval is untouched");
        assert!(requests.explain("a", second, "why").is_err(), "and its review stays approved");
    }

    /// Fix A: a rollback keyed by refusal opens only that refusal's review, and an approval whose permit was already
    /// spent keeps its review closed: reopening it would allow a second hop-1 send for a letter that already went.
    #[test]
    fn a_rollback_opens_only_its_own_review_and_not_one_already_spent() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let first = requests.open_review("a", 8, "one", "to").unwrap();
        requests.approve(first).unwrap();
        requests.user_message_started("a");
        let second = requests.open_review("a", 8, "two", "to").unwrap();
        requests.approve(second).unwrap();

        // Rolling back the *first* refusal must not take the second one, which the actor holds now.
        requests.roll_back_unstarted(first, false);
        assert_eq!(requests.take_permit("a"), Some(second), "the second permit is untouched");
        assert!(requests.explain("a", second, "why").is_err(), "and its review stays approved");

        // A permit already spent by a send that went: its rollback gives nothing back and leaves the review closed.
        requests.start_turn("c", Turn::Chat(8));
        let sent = requests.open_review("c", 8, "three", "to").unwrap();
        requests.approve(sent).unwrap();
        assert_eq!(requests.claim_approved_send("c", "c", None, "to", "three").unwrap(), Claimed::Ready(sent));
        requests.roll_back_unstarted(sent, false);
        assert!(requests.explain("c", sent, "why").is_err(), "a letter that already went is not approved again");
    }

    /// A notice that could not be saved spends nothing the network can see. The same letter can be claimed again.
    /// The queue count stays: the send guard gives that place back. A later review, or a refusal that is not this
    /// one, is not given a permit.
    #[test]
    fn a_save_that_never_sent_gives_the_same_letter_back() {
        let (requests, refusal) = a_refused_letter_approved_and_claimed();
        assert_eq!(requests.0.locked().messages, 1);
        assert!(requests.restore_unsent_permit("a", refusal));
        assert_eq!(requests.0.locked().messages, 1, "the queue place is the send guard's to give back");
        assert!(requests.explain("a", refusal, "why").is_err(), "the review stays approved");
        assert!(!requests.restore_unsent_permit("a", refusal), "the permit is already back");
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "to", "other").unwrap(),
            Claimed::OtherLetter,
            "a different letter still does not take it"
        );
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::Ready(refusal));

        assert!(!requests.restore_unsent_permit("a", refusal + 1), "another refusal is not this permit");
        requests.user_message_started("a");
        assert!(!requests.restore_unsent_permit("a", refusal), "a review the user closed stays closed");
    }

    /// The state the save-failure tests start from: review on, `a`'s turn at hop 8, one refused letter approved
    /// and its permit already spent by the send whose notice could not be saved. The positive claim of that same
    /// letter is asserted here; each test decides what happens to the permit next.
    fn a_refused_letter_approved_and_claimed() -> (Requests, u64) {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::Ready(refusal));
        (requests, refusal)
    }

    /// The permit is already spent when the notice fails. A denial in that window must stick:
    /// `deny` sets `denied` and does not clear `approved`, so giving the permit back would send
    /// the letter the user just refused.
    #[test]
    fn a_denial_before_the_save_failure_is_not_given_back() {
        let (requests, refusal) = a_refused_letter_approved_and_claimed();
        requests.deny(refusal).unwrap();
        assert!(!requests.restore_unsent_permit("a", refusal), "a denial after the permit was spent is not undone");
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::None);
    }

    /// Review turned off while the approved notice was being saved: its permit was already spent, so dropping
    /// pending permits could not see it. The approval must not come back when review is turned on again; the review
    /// is reopened so the lead decides afresh.
    #[test]
    fn a_review_turned_off_before_the_save_failure_is_not_given_back() {
        let (requests, refusal) = a_refused_letter_approved_and_claimed();
        requests.set_review_on(false);
        assert!(!requests.restore_unsent_permit("a", refusal), "the switched-off approval is not restored");
        requests.set_review_on(true);
        assert!(
            !requests.restore_unsent_permit("a", refusal),
            "the review is not still approved: with review back on, this would hand the old letter a permit"
        );
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "to", "text").unwrap(),
            Claimed::None,
            "no old approval can send after review comes back on"
        );
        assert!(requests.explain("a", refusal, "why").is_ok(), "the review is open for a fresh decision");
    }

    /// Review turned off and back on before the failed save reaches the restore: the switch is on again, but the
    /// approval was made before the user turned review off, so it must not come back.
    #[test]
    fn a_review_turned_off_and_on_before_the_save_failure_is_not_given_back() {
        let (requests, refusal) = a_refused_letter_approved_and_claimed();
        requests.set_review_on(false);
        requests.set_review_on(true);
        assert!(
            !requests.restore_unsent_permit("a", refusal),
            "an approval made before review was turned off is not given back"
        );
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "to", "text").unwrap(),
            Claimed::None,
            "the old approval cannot send after review comes back on"
        );
        assert!(requests.explain("a", refusal, "why").is_ok(), "the review is open for a fresh decision");
    }

    /// Turning review off drops every approval and opens the reviews they closed, in one step. A review whose letter
    /// already went keeps its closed state: there is no permit to give back, and reopening it would allow a second
    /// hop-1 send.
    #[test]
    fn turning_review_off_opens_the_reviews_it_drops() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        // A second review whose letter has already gone: its permit is spent.
        requests.start_turn("c", Turn::Chat(8));
        let sent = requests.open_review("c", 8, "sent text", "to").unwrap();
        requests.approve(sent).unwrap();
        assert_eq!(requests.claim_approved_send("c", "c", None, "to", "sent text").unwrap(), Claimed::Ready(sent));

        requests.set_review_on(false);
        assert_eq!(requests.take_permit("a"), None, "the unspent approval's permit is gone");

        requests.set_review_on(true);
        assert!(requests.explain("a", refusal, "why").is_ok(), "the unspent review is open again, not stranded");
        assert!(requests.explain("c", sent, "why").is_err(), "a letter that already went is not approved again");
    }

    /// Fix C: the approval is the SHA-256 of the excerpt the lead is shown, not of the whole body. Two letters that
    /// share their first 400 bytes are the same letter to the lead, so the retry is accepted for either; a letter
    /// that reads differently inside the excerpt is not.
    #[test]
    fn the_approval_matches_the_excerpt_the_lead_reads() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refused = format!("{}tail one", "x".repeat(MAX_REVIEW_TEXT));
        let other_tail = format!("{}tail two", "x".repeat(MAX_REVIEW_TEXT));
        let refusal = requests.open_review("a", 8, &refused, "desk").unwrap();
        requests.approve(refusal).unwrap();
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "desk", &other_tail).unwrap(),
            Claimed::Ready(refusal),
            "beyond the excerpt the lead sees, the two letters are the same"
        );

        requests.set_review_on(true);
        // A fresh actor: `a`'s first review is still registered, and one bot opens one review at a time.
        requests.start_turn("c", Turn::Chat(8));
        let second = requests.open_review("c", 8, "readable text", "desk").unwrap();
        requests.approve(second).unwrap();
        assert_eq!(
            requests.claim_approved_send("c", "c", None, "desk", "different text").unwrap(),
            Claimed::OtherLetter,
            "a difference the lead could read is a different letter"
        );
    }

    /// Fix C: the same `name@computer` on two networks is two different bots, so an approval for one must not send
    /// to the other.
    #[test]
    fn an_approval_is_for_one_network_and_address() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "text", "home:ada@desk").unwrap();
        requests.approve(refusal).unwrap();
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "work:ada@desk", "text").unwrap(),
            Claimed::OtherLetter,
            "the same address on another network is another bot"
        );
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "home:ada@desk", "text").unwrap(),
            Claimed::Ready(refusal)
        );
    }

    #[test]
    fn a_different_letter_does_not_spend_the_approval() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", Turn::Chat(8));
        let refusal = requests.open_review("a", 8, "the refused letter", "other@desk").unwrap();
        requests.approve(refusal).unwrap();
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "other@desk", "a different letter").unwrap(),
            Claimed::OtherLetter
        );
        assert_eq!(requests.0.locked().messages, 0);
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "elsewhere", "the refused letter").unwrap(),
            Claimed::OtherLetter
        );
        assert_eq!(
            requests.claim_approved_send("a", "a", None, "other@desk", "the refused letter").unwrap(),
            Claimed::Ready(refusal)
        );
    }

    #[test]
    fn revoking_one_approval_leaves_another_actors_permit() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let one = requests.open_review("a", 8, "one", "desk").unwrap();
        let two = requests.open_review("b", 8, "two", "other").unwrap();
        requests.approve(one).unwrap();
        requests.approve(two).unwrap();
        requests.revoke_matching_permit(one);
        assert_eq!(requests.take_permit("a"), None);
        assert_eq!(requests.take_permit("b"), Some(two));
    }
}
