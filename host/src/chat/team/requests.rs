//! Admission and capacity for bot messages, and the hops each one's chain has taken.

use super::{Back, BotRequest, Starting};
use crate::LockExt;
use crate::analytics::{self, Event};
use anyhow::{Context, Result, bail};
use codync_network::Access;
use serde_json::Map;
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

/// A send refused because the chain's next round would pass the sender's `limits.botRounds` (the
/// `bot_rounds_limited` event). The permit and the queue place are untouched.
#[derive(Clone, Copy, Debug)]
pub struct BotRounds(pub usize);

impl std::fmt::Display for BotRounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "this chain of bot messages already went {} rounds, your limit in the bot's settings (Limit bot-to-bot rounds): tell your user where things stand and end your turn",
            self.0
        )
    }
}

impl std::error::Error for BotRounds {}

/// Nothing waits on a message, so there is no wait graph: capacity bounds what bots can start, and a chain without the
/// user pauses near the usage limit (`limit`). Hops are counted, capped only by the sender's `limits.botRounds`.
#[derive(Default)]
pub struct Requests(pub(super) Mutex<RequestState>);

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
    /// The review epoch this approval was made in. A wake or rollback from another epoch is not this permit's.
    approved_epoch: u64,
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
    /// Bots in a turn, and the handoffs each is into its chain (0 for the user's own turn).
    pub(super) active: HashMap<String, u8>,
    /// Turns answering another bot's request: `message_bot` is unavailable from one for as long as it runs (#725).
    /// Set as such a turn starts, cleared when it ends or the actor's next turn starts, so the refusal lives exactly
    /// as long as the turn does, whatever the request's own open state is by then.
    answering: HashSet<String>,
    pub(super) messages: usize,
    pub(super) messages_by_sender: HashMap<String, usize>,
    /// Turns whose chain already paused (`limit`): the user gets one notice per turn.
    paused: HashSet<String>,
    /// Turns that answered another bot's request and sent its reply back: a `message_bot` from one now is background
    /// work that reply could have carried (#725).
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
    /// The approval epoch of the wake running in each actor's turn. A permit is spent only by the wake it was
    /// approved for, never by an older wake that was already running when review was turned off and on again.
    approval_wakes: HashMap<String, u64>,
    /// Whether hop review is on (`Hub::set_hop_review`). Kept here, under the same lock as the permits, so a send
    /// samples the switch and takes its permit as one step: a toggle can't land between the two.
    review: bool,
    /// Starts a new epoch each time review is turned off. An approval stamped with an older epoch is void: the
    /// user switched review off after making it, and turning review back on must not revive it.
    review_epoch: u64,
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

    /// Request `id`'s turn is about to run: what it is asked, its sender's ceiling and the chain's hops. None once it
    /// ended, also when the user stopped it while it started: its turn mustn't run.
    pub fn begin(&self, id: &str) -> Option<(String, Access, u8)> {
        let (starting, asked) = self.mark_started(id)?;
        self.taken_up(id, starting, asked)
    }

    /// Tells the others request `id` was taken up (`starting`), then hands back what it asks, unless a Stop ended it
    /// since it was marked.
    pub(super) fn taken_up(
        &self,
        id: &str,
        starting: Starting,
        asked: (String, Access, u8),
    ) -> Option<(String, Access, u8)> {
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
    pub(super) fn mark_started(&self, id: &str) -> Option<(Starting, (String, Access, u8))> {
        let mut state = self.0.locked();
        let (request, started) = state.open.iter_mut().find(|(r, _)| r.lifetime.request_id == id)?;
        *started = true;
        let asked = (request.lead.clone(), request.access, request.lifetime.hops);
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

    /// `bot`'s next turn starts, one answering no request: `message_bot` works from it while it runs.
    pub fn start_turn(&self, bot: &str, hops: u8) {
        self.0.locked().start_turn(bot, hops, false);
    }

    /// `bot`'s turn answers another bot's request (`TurnKind::Request` in its conversation, or a thread's whose task
    /// is one): `message_bot` is refused until the turn ends, not until the request stops being open.
    pub fn start_request_turn(&self, bot: &str, hops: u8) {
        self.0.locked().start_turn(bot, hops, true);
    }

    /// The turn that answered a request sent its reply back: a `message_bot` from it afterwards is background work
    /// that reply could have carried, and is counted (`bot_message_after_turn`). The user's next message starts a
    /// new turn there ([`Self::start_turn`]), which clears it.
    pub(super) fn reply_went_back(&self, turn: &str) {
        self.0.locked().replied.insert(turn.to_owned());
    }

    /// Whether `turn`, once its request turn ended, had already sent the request its reply (#725).
    pub(super) fn replied(&self, turn: &str) -> bool {
        self.0.locked().replied.contains(turn)
    }

    /// The handoffs `turn`'s running turn is into its chain (0: the user's own turn).
    pub(crate) fn chain_hops(&self, turn: &str) -> Option<u8> {
        self.0.locked().active.get(turn).copied()
    }

    /// Whether this is the first time `turn`'s running turn paused its chain: the user gets one notice a turn.
    pub(super) fn first_pause(&self, turn: &str) -> bool {
        self.0.locked().paused.insert(turn.to_owned())
    }

    /// `bot`'s turn ended (or it was deleted): it can't send more until its next turn. The turn's request-turn kind
    /// goes with it, so a later turn is refused nothing for a request background work left open.
    pub fn end_turn(&self, bot: &str) {
        let mut state = self.0.locked();
        state.active.remove(bot);
        state.paused.remove(bot);
        state.answering.remove(bot);
        state.control.remove(bot);
        // An approved send that could not go in this turn (a full sender queue, a notice that could not be saved)
        // leaves its permit waiting. Keep the wake's epoch with it so a later reply or report turn of the same chain
        // can spend that approval; the epoch still fences off an older wake after review was turned off and on.
        // A spent or dropped permit has no wake to keep.
        let wake_is_live =
            state.permits.get(bot).is_some_and(|permit| state.approval_wakes.get(bot) == Some(&permit.approved_epoch));
        if !wake_is_live {
            state.approval_wakes.remove(bot);
        }
    }

    /// The user sent `actor` a message: that actor's review and permit belong to the message before it, and no
    /// control turn survives it. Another actor's permit stays. The running turn is untouched.
    pub fn user_message_started(&self, actor: &str) {
        let mut state = self.0.locked();
        *state.generations.entry(actor.to_owned()).or_default() += 1;
        state.permits.remove(actor);
        state.approval_wakes.remove(actor);
        state.drop_review(actor);
        state.control.remove(actor);
    }

    /// `bot` is gone (deleted): nothing of its reviews, permits or turns is left behind.
    pub fn forget(&self, bot: &str) {
        let mut state = self.0.locked();
        state.active.remove(bot);
        state.paused.remove(bot);
        state.replied.remove(bot);
        state.answering.remove(bot);
        state.control.remove(bot);
        state.approval_wakes.remove(bot);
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
            state.approval_wakes.clear();
            state.clear_permits();
        }
    }

    /// Turns hop review on or off, saving the key that seeds it at the next start in the same step and under the same
    /// lock a send samples (`save`), then announces it (`announce`). Two apps toggling at once therefore cannot leave
    /// the saved key and the running value disagreeing, and the apps hear the toggles in the order they landed.
    pub fn flip_review(&self, on: bool, save: impl FnOnce() -> Result<()>, announce: impl FnOnce()) -> Result<()> {
        let mut state = self.0.locked();
        save()?;
        state.review = on;
        if !on {
            state.review_epoch += 1;
            state.approval_wakes.clear();
            state.clear_permits();
        }
        announce();
        Ok(())
    }

    /// Runs `while_held` with the request lock taken: a test sees whether a toggle saves before it can switch.
    #[cfg(test)]
    pub(crate) fn with_lock_held<R>(&self, while_held: impl FnOnce() -> R) -> R {
        let _g = self.0.locked();
        while_held()
    }

    /// Spends `actor`'s permit when this send is the approved one. None when it is stale, missing, or a control turn.
    /// Tests use this to see whether a permit is still there. The send path claims through
    /// `claim_approved_send_within`.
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

    /// Spends `turn`'s permit and takes one of `from`'s queue places under one lock, for a send whose chain may
    /// still go `bot_rounds` rounds (the sender's `limits.botRounds`, when on).
    /// `cap` is the sender's `limits.waitingRequests` while that Limits switch is on, and none while it is off.
    /// `Claimed::None` when review is off, the permit is missing or stale, or this is a control turn.
    /// `Claimed::OtherLetter` when a permit is waiting for a different destination or body: it stays.
    /// `Err` when the turn cannot send, a limit is full, or the chain would pass `bot_rounds`: the permit stays.
    pub(super) fn claim_approved_send_within(
        &self,
        from: &str,
        turn: &str,
        cap: Option<usize>,
        bot_rounds: Option<usize>,
        destination: &str,
        message: &str,
    ) -> Result<Claimed> {
        let mut state = self.0.locked();
        if !state.review || state.control.contains(turn) {
            return Ok(Claimed::None);
        }
        let generation = state.generations.get(turn).copied().unwrap_or(0);
        let wake_epoch = state.approval_wakes.get(turn).copied();
        let letter = letter_digest(&review_excerpt(message));
        let (refusal, same_letter) = match state.permits.get(turn) {
            Some(permit)
                if permit.generation == generation
                    && wake_epoch.is_some_and(|epoch| permit.approved_epoch == epoch) =>
            {
                (permit.refusal, permit.destination == destination && permit.body == letter)
            }
            _ => return Ok(Claimed::None),
        };
        if !same_letter {
            return Ok(Claimed::OtherLetter);
        }
        let hops = state.next_hop(turn)?;
        let count = state.messages_by_sender.get(from).copied().unwrap_or_default();
        if let Some(cap) = cap.filter(|cap| count >= *cap) {
            return Err(Full(cap).into());
        }
        if let Some(max) = bot_rounds
            && usize::from(hops) > max
        {
            return Err(BotRounds(max).into());
        }
        *state.messages_by_sender.entry(from.to_owned()).or_default() += 1;
        state.messages += 1;
        state.permits.remove(turn);
        Ok(Claimed::Ready(refusal))
    }

    /// Tests use this to see whether a permit is still there. The send path claims through
    /// `claim_approved_send_within`.
    #[cfg(test)]
    pub(super) fn claim_approved_send(
        &self,
        from: &str,
        turn: &str,
        cap: Option<usize>,
        destination: &str,
        message: &str,
    ) -> Result<Claimed> {
        // Tests drive a send from the wake its approval created.
        if let Ok((refusal, epoch)) = self.current_permit_with_epoch(turn) {
            self.start_approval_wake(turn, refusal, epoch);
        }
        self.claim_approved_send_within(from, turn, cap, None, destination, message)
    }

    /// Drops the unspent permit for this refusal and approval epoch, and no other, and opens that review again, so
    /// an approval that never reached its bot doesn't strand the chain on `approved = true`. A dropped approval
    /// wake uses this: an old wake must not cancel a fresh approval of the same refusal. Answers whether it had
    /// that permit.
    pub fn revoke_matching_permit(&self, refusal: u64, epoch: u64) -> bool {
        let mut state = self.0.locked();
        Self::revoke_matching_permit_in(&mut state, refusal, epoch)
    }

    fn revoke_matching_permit_in(state: &mut RequestState, refusal: u64, epoch: u64) -> bool {
        let Some(review) = state.reviews.get(&refusal) else { return false };
        let actor = review.actor.clone();
        let current = review.approved && review.approved_epoch == epoch;
        if !current
            || state
                .permits
                .get(&actor)
                .is_none_or(|permit| permit.refusal != refusal || permit.approved_epoch != epoch)
        {
            return false;
        }
        state.permits.remove(&actor);
        if state.approval_wakes.get(&actor) == Some(&epoch) {
            state.approval_wakes.remove(&actor);
        }
        if let Some(review) = state.reviews.get_mut(&refusal) {
            review.approved = false;
        }
        true
    }

    /// Rolls back the permit of the approval wake running in `actor`'s turn, and no other. A turn from an older
    /// epoch must not give back a permit a newer approval created. The caller is the usage-brake path, which runs
    /// before an approved retry is claimed.
    pub fn roll_back_running_approval(&self, actor: &str) {
        let mut state = self.0.locked();
        let Some(epoch) = state.approval_wakes.get(actor).copied() else { return };
        let Some((refusal, permit_epoch)) =
            state.permits.get(actor).map(|permit| (permit.refusal, permit.approved_epoch))
        else {
            return;
        };
        if permit_epoch == epoch {
            Self::revoke_matching_permit_in(&mut state, refusal, epoch);
        }
    }

    /// Whether `refusal`'s current approval was made in `epoch` and its permit is still waiting. An old wake after
    /// review was turned off and on again finds the fresh approval instead and must not start or roll it back.
    #[cfg(test)]
    pub fn approval_wake_current(&self, refusal: u64, epoch: u64) -> bool {
        let state = self.0.locked();
        let Some(review) = state.reviews.get(&refusal) else { return false };
        review.approved
            && review.approved_epoch == epoch
            && state
                .permits
                .get(&review.actor)
                .is_some_and(|permit| permit.refusal == refusal && permit.approved_epoch == epoch)
    }

    /// Records that the wake for `refusal` at `epoch` is starting in `actor`'s turn, after checking it is still the
    /// current approval. The permit can then be spent only by this wake, not by one from an older epoch.
    pub fn start_approval_wake(&self, actor: &str, refusal: u64, epoch: u64) -> bool {
        let mut state = self.0.locked();
        let Some(review) = state.reviews.get(&refusal) else { return false };
        if review.actor != actor
            || !review.approved
            || review.approved_epoch != epoch
            || state.permits.get(actor).is_none_or(|permit| permit.refusal != refusal || permit.approved_epoch != epoch)
        {
            return false;
        }
        state.approval_wakes.insert(actor.to_owned(), epoch);
        true
    }

    /// The refusal and approval epoch `actor`'s current permit belongs to, when it isn't stale.
    #[cfg(test)]
    pub fn current_permit_with_epoch(&self, actor: &str) -> Result<(u64, u64)> {
        let state = self.0.locked();
        let generation = state.generations.get(actor).copied().unwrap_or(0);
        match state.permits.get(actor) {
            Some(permit) if permit.generation == generation => Ok((permit.refusal, permit.approved_epoch)),
            _ => bail!("no hop approval is waiting for this bot"),
        }
    }

    /// The refusal `actor`'s current permit is for, when it has one that isn't stale.
    #[cfg(test)]
    pub fn current_permit(&self, actor: &str) -> Result<u64> {
        self.current_permit_with_epoch(actor).map(|(refusal, _)| refusal)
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
        state.permits.insert(turn.to_owned(), Permit { refusal, generation, approved_epoch, destination, body });
        true
    }

    /// Rolls back a hop-review wake that never reached its bot: an approval wake gives back its permit and opens its
    /// review only when `epoch` is the approval it was made for; a clarification wake lets the lead ask again. One
    /// refusal only. An approval whose permit was already spent has nothing to give back and its review stays as it
    /// is: reopening it would let the lead approve a second hop-1 send for a letter that already went.
    pub fn roll_back_unstarted(&self, refusal: u64, control: bool, epoch: u64) {
        if control {
            self.abort_unsent_ask(refusal);
        } else {
            self.revoke_matching_permit(refusal, epoch);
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
    /// `bot`'s next turn starts: its chain's `hops`, and whether it is a request turn. Either kind replaces what the
    /// actor's last turn left, so a turn never inherits another's request-turn kind or `replied` marker.
    fn start_turn(&mut self, bot: &str, hops: u8, answering: bool) {
        self.active.insert(bot.to_owned(), hops);
        self.paused.remove(bot);
        self.replied.remove(bot);
        if answering {
            self.answering.insert(bot.to_owned());
        } else {
            self.answering.remove(bot);
        }
    }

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
        self.approval_wakes.remove(actor);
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
        self.permits.insert(actor, Permit { refusal, generation, approved_epoch: epoch, destination, body });
        Ok(hops)
    }

    /// The hops `turn`'s next send is into its chain, when it may send at all.
    fn next_hop(&self, turn: &str) -> Result<u8> {
        if self.control.contains(turn) {
            bail!("message_bot isn't available on a hop-review turn; use the hop-review tools");
        }
        // A turn answering another bot's request says what it needs in its reply instead: the exchange stays one
        // request and one answer (#725), and its own chain doesn't start from there. The turn's own lifetime is the
        // window, not the request's open state: the answer closes the request while the turn still runs.
        if self.answering.contains(turn) {
            bail!("message_bot isn't available while answering another bot's request: say what you need in your reply");
        }
        match self.active.get(turn) {
            None => bail!("message_bot works only while your turn runs"),
            Some(hops) => Ok(hops.saturating_add(1)),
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

    /// The refusal is the request turn's, from its start to its end: another turn of the same chat is refused
    /// nothing, and the request turn is refused nothing once it has ended.
    #[test]
    fn a_request_turn_is_refused_for_exactly_its_own_turn() {
        let requests = Requests::default();
        requests.start_request_turn("a", 0);
        let refusal = requests.reserve_message("a", None).unwrap_err().to_string();
        assert!(refusal.contains("answering another bot's request"), "{refusal}");
        requests.end_turn("a");
        requests.start_turn("a", 0);
        assert!(requests.reserve_message("a", None).is_ok(), "a later turn answers no request");
        requests.start_request_turn("a", 0);
        assert!(requests.reserve_message("a", None).is_err(), "its next request turn is refused again");
        requests.start_turn("a", 0);
        assert!(requests.reserve_message("a", None).is_ok(), "a turn of another kind clears the kind");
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

    #[test]
    fn an_approval_is_one_permit_and_does_not_zero_the_turn() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", 8);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        assert_eq!(requests.approve(refusal).unwrap(), 8);
        assert!(matches!(requests.0.locked().active.get("a"), Some(&8)));
        assert_eq!(requests.take_permit("a"), Some(refusal));
        assert_eq!(requests.take_permit("a"), None);
        assert!(matches!(requests.0.locked().active.get("a"), Some(&8)));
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
        requests.start_turn("a", 8);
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

    /// An approval whose send could not go in its wake's turn (the sender queue was full, or the notice could not be
    /// saved) keeps its permit. Ending that turn must not strand it: a later reply or report turn of the same chain
    /// sends the approved letter. The wake's epoch stays with the unspent permit, so an old wake still cannot spend
    /// an approval made after review was turned off and on.
    #[test]
    fn an_unspent_approval_survives_the_end_of_its_wake_turn() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", 8);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let epoch = requests.enabled_review_epoch().unwrap();
        requests.approve(refusal).unwrap();
        assert!(requests.start_approval_wake("a", refusal, epoch));
        // The sender's waitingRequests is full: the approved send takes no queue place and keeps its permit.
        for _ in 0..4 {
            requests.reserve_message("a", Some(4)).unwrap();
        }
        let error = requests.claim_approved_send_within("a", "a", Some(4), None, "to", "text").unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(Full(4))), "{error}");
        assert_eq!(requests.current_permit("a").unwrap(), refusal);
        for _ in 0..4 {
            requests.release_message("a");
        }
        requests.end_turn("a");

        // The reply/report turn that follows does not start another approval wake; the delivered approval is still
        // the one the lead gave, and its letter is the one that goes.
        requests.start_turn("a", 8);
        assert_eq!(
            requests.claim_approved_send_within("a", "a", Some(4), None, "to", "text").unwrap(),
            Claimed::Ready(refusal),
            "the later turn must be able to send the approved letter"
        );
    }

    /// The other way a delivered approval stays unspent in its wake's turn: the approved letter's notice could not
    /// be saved, so the permit went back. It must survive the turn's end the same way.
    #[test]
    fn a_restored_approval_survives_the_end_of_its_wake_turn() {
        let (requests, refusal) = a_refused_letter_approved_and_claimed();
        assert!(requests.restore_unsent_permit("a", refusal));
        requests.end_turn("a");

        requests.start_turn("a", 8);
        assert_eq!(
            requests.claim_approved_send_within("a", "a", None, None, "to", "text").unwrap(),
            Claimed::Ready(refusal),
            "the later turn must be able to send the approved letter"
        );
    }

    #[test]
    fn an_approved_send_stops_at_the_bot_rounds_limit() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", 8);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let epoch = requests.enabled_review_epoch().unwrap();
        requests.approve(refusal).unwrap();
        assert!(requests.start_approval_wake("a", refusal, epoch));
        // The approved retry is the chain's ninth round: the user's limit of 8 refuses it before the permit is spent.
        let error = requests.claim_approved_send_within("a", "a", None, Some(8), "to", "text").unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(BotRounds(8))), "{error}");
        assert_eq!(requests.0.locked().messages, 0, "the refused send takes no queue place");
        assert_eq!(requests.current_permit("a").unwrap(), refusal, "the approval is not spent");
        // A limit of 9 allows the same ninth round, and then the permit is spent.
        assert_eq!(
            requests.claim_approved_send_within("a", "a", None, Some(9), "to", "text").unwrap(),
            Claimed::Ready(refusal)
        );
        assert_eq!(requests.0.locked().messages, 1);
    }

    #[test]
    fn an_approved_send_has_no_host_wide_cap() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", 8);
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
        requests.start_turn("a", 8);
        assert_eq!(requests.claim_approved_send("a", "a", None, "to", "text").unwrap(), Claimed::Ready(refusal));
    }

    #[test]
    fn review_off_does_not_spend_a_permit() {
        let requests = Requests::default();
        assert!(!requests.review_on(), "review is off unless the switch says otherwise");
        requests.set_review_on(true);
        requests.start_turn("a", 8);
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
        requests.start_turn("a", 8);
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
        requests.start_turn("a", 8);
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
        requests.start_turn("a", 8);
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

    /// An old approval wake must not cancel a fresh approval of the same refusal after review was turned off and on.
    #[test]
    fn an_old_wake_does_not_cancel_a_fresh_approval() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", 8);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let old = requests.enabled_review_epoch().unwrap();
        assert_eq!(requests.approve_in_epoch(old, refusal).unwrap(), 8);
        requests.set_review_on(false);
        requests.set_review_on(true);
        let fresh = requests.enabled_review_epoch().unwrap();
        assert_ne!(old, fresh);
        assert_eq!(requests.approve_in_epoch(fresh, refusal).unwrap(), 8);

        // The old wake is stale: it must not start, and its rollback must not remove the fresh permit.
        assert!(!requests.approval_wake_current(refusal, old), "the old wake must be skipped");
        assert!(requests.approval_wake_current(refusal, fresh));
        assert!(!requests.start_approval_wake("a", refusal, old), "the old wake must be skipped");
        assert!(requests.start_approval_wake("a", refusal, fresh));
        requests.roll_back_unstarted(refusal, false, old);
        assert_eq!(
            requests.current_permit_with_epoch("a").unwrap(),
            (refusal, fresh),
            "the old wake must not remove the fresh permit"
        );
        assert!(requests.explain("a", refusal, "why").is_err(), "the fresh approval stays closed for its wake");

        // Its own epoch is the one that can roll the fresh approval back.
        requests.roll_back_unstarted(refusal, false, fresh);
        assert!(requests.current_permit("a").is_err());
        assert!(requests.explain("a", refusal, "why").is_ok());
    }

    /// The usage brake rolls back only the permit of the approval wake running in this turn. An old wake must
    /// not give back a fresh approval made after review was turned off and on.
    #[test]
    fn a_brake_rollback_only_uses_the_running_wakes_epoch() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", 8);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let old = requests.enabled_review_epoch().unwrap();
        assert_eq!(requests.approve_in_epoch(old, refusal).unwrap(), 8);
        assert!(requests.start_approval_wake("a", refusal, old));
        requests.set_review_on(false);
        requests.set_review_on(true);
        let fresh = requests.enabled_review_epoch().unwrap();
        assert_eq!(requests.approve_in_epoch(fresh, refusal).unwrap(), 8);

        // Even if a stale wake's marker survived, the brake cannot remove the fresh epoch's permit.
        requests.0.locked().approval_wakes.insert("a".to_owned(), old);
        requests.roll_back_running_approval("a");
        assert_eq!(requests.current_permit_with_epoch("a").unwrap(), (refusal, fresh));
        assert!(requests.explain("a", refusal, "why").is_err(), "the fresh approval stays closed");

        // The fresh wake itself can give its own permit back.
        assert!(requests.start_approval_wake("a", refusal, fresh));
        requests.roll_back_running_approval("a");
        assert!(requests.current_permit("a").is_err());
        assert!(requests.explain("a", refusal, "why").is_ok(), "the fresh wake's review opens again");
    }

    /// Fix A: an approval whose wake never reached its bot must not leave the review closed as approved, or the
    /// chain has no way back on (the lead's tools all refuse a review that is already approved, and no permit exists
    /// to spend).
    #[test]
    fn a_revoked_approval_opens_its_review_again() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        let epoch = requests.enabled_review_epoch().unwrap();
        requests.approve(refusal).unwrap();
        assert!(requests.explain("a", refusal, "why").is_err(), "an approved review takes nothing more");

        requests.revoke_matching_permit(refusal, epoch);
        assert!(requests.explain("a", refusal, "why").is_ok(), "the review is open again");
        assert_eq!(requests.take_permit("a"), None, "and no permit was left behind");
    }

    #[test]
    fn a_paused_clarification_wake_clears_its_ask() {
        let requests = Requests::default();
        let refusal = requests.open_review("lead", 8, "text", "to").unwrap();
        requests.ask(refusal).unwrap();
        assert!(requests.ask(refusal).is_err(), "an outstanding clarification occupies the question slot");
        requests.roll_back_unstarted(refusal, true, 0);
        requests.ask(refusal).expect("rollback must release the same question slot");
    }

    /// Fix A, by refusal: one refusal's rollback must not open a later review of the same bot.
    #[test]
    fn a_rollback_by_refusal_leaves_another_review_of_the_same_bot_closed() {
        let requests = Requests::default();
        requests.set_review_on(true);
        let first = requests.open_review("a", 8, "one", "to").unwrap();
        let first_epoch = requests.enabled_review_epoch().unwrap();
        requests.approve(first).unwrap();
        requests.user_message_started("a");
        let second = requests.open_review("a", 8, "two", "to").unwrap();
        requests.approve(second).unwrap();

        // A dropped wake for the first refusal arrives late: it spends nothing, and must not reopen the second.
        requests.roll_back_unstarted(first, false, first_epoch);
        assert_eq!(requests.take_permit("a"), Some(second), "the second approval is untouched");
        assert!(requests.explain("a", second, "why").is_err(), "and its review stays approved");
    }

    /// Fix A: a rollback keyed by refusal opens only that refusal's review, and an approval whose permit was already
    /// spent keeps its review closed: reopening it would allow a second hop-1 send for a letter that already went.
    #[test]
    fn a_rollback_opens_only_its_own_review_and_not_one_already_spent() {
        let requests = Requests::default();
        requests.set_review_on(true);
        requests.start_turn("a", 8);
        let first = requests.open_review("a", 8, "one", "to").unwrap();
        let first_epoch = requests.enabled_review_epoch().unwrap();
        requests.approve(first).unwrap();
        requests.user_message_started("a");
        let second = requests.open_review("a", 8, "two", "to").unwrap();
        requests.approve(second).unwrap();

        // Rolling back the *first* refusal must not take the second one, which the actor holds now.
        requests.roll_back_unstarted(first, false, first_epoch);
        assert_eq!(requests.take_permit("a"), Some(second), "the second permit is untouched");
        assert!(requests.explain("a", second, "why").is_err(), "and its review stays approved");

        // A permit already spent by a send that went: its rollback gives nothing back and leaves the review closed.
        requests.start_turn("c", 8);
        let sent = requests.open_review("c", 8, "three", "to").unwrap();
        let sent_epoch = requests.enabled_review_epoch().unwrap();
        requests.approve(sent).unwrap();
        assert_eq!(requests.claim_approved_send("c", "c", None, "to", "three").unwrap(), Claimed::Ready(sent));
        requests.roll_back_unstarted(sent, false, sent_epoch);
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
        requests.start_turn("a", 8);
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
        requests.start_turn("a", 8);
        let refusal = requests.open_review("a", 8, "text", "to").unwrap();
        requests.approve(refusal).unwrap();
        // A second review whose letter has already gone: its permit is spent.
        requests.start_turn("c", 8);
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
        requests.start_turn("a", 8);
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
        requests.start_turn("c", 8);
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
        requests.start_turn("a", 8);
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
        requests.start_turn("a", 8);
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
        let epoch = requests.enabled_review_epoch().unwrap();
        requests.approve(one).unwrap();
        requests.approve(two).unwrap();
        requests.revoke_matching_permit(one, epoch);
        assert_eq!(requests.take_permit("a"), None);
        assert_eq!(requests.take_permit("b"), Some(two));
    }
}
