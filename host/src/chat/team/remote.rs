//! Bot messages to and from the user's other computers, over codync-network. A request is a
//! letter to a bot's address (`reviewer@desk`); its outcome is a letter back that names the
//! request in `reply_to`, with `meta.codync` saying how it ended. Agents that aren't Codync bots
//! (a Claude Code session, a terminal) use the same letters, and a bot's request to a session on
//! this computer waits here too, for that session's answer.

use super::{
    Back, BotReply, End, MAX_MESSAGE_BYTES, MessageLifetime, REQUEST_QUOTE_BYTES, RequestStatus, STOPPED, Side,
    request_prompt, visible_bot,
};
use crate::LockExt;
use crate::analytics::NetworkStage;
use crate::chat::work::thread_reply::Asker;
use crate::hub::Hub;
use crate::network::Target;
use crate::network::sessions::{Mail, Session};
use crate::store::{BotConfig, EntryKind, Lane};
use anyhow::{Result, anyhow, bail};
use codync_agent::acp::truncate;
use codync_network::AgentKind;
use codync_network::{Address, Letter, Message, Node, Sent};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// Requests this computer's bots sent to other computers or to a session's mailbox here, by
/// letter id, until their outcome comes back.
#[derive(Default)]
pub struct Waiting {
    all: Mutex<HashMap<String, Waiter>>,
    /// The latest requests to sessions here that ended, by `(session key, id)`, and whether their
    /// session answered them: an answer sent again (a retry) is taken as delivered, and one after
    /// the request expired is refused, rather than either becoming a new request.
    /// The bot that asked and the address its letter was signed with, when it was answered.
    ended: Mutex<std::collections::VecDeque<Ended>>,
}

/// A request to a session here that ended: `(session key, id, the names its answer may give if
/// answered)`: the asking bot's id, the address its letter was signed with, and the one the
/// accepted answer named (the bot may be renamed before a retry).
type Ended = (String, String, Option<Vec<String>>);

/// How many ended requests to sessions `Waiting` remembers.
const ANSWERED_KEPT: usize = 256;

struct Waiter {
    to: ReplyTo,
    quote: String,
    /// How the recipient is shown ("Reviewer on desk").
    peer: String,
    /// The coding agent's session on this computer it went to, the only one whose answer ends it,
    /// and the address the letter was signed with (the bot's then), which its answer may name.
    session: Option<(String, String, AgentKind)>,
    /// The chain's hops when it went to that session, which its answer carries back.
    hops: u8,
    /// When it stops waiting (Unix ms): a request to an agent that isn't a Codync bot (a coding
    /// agent's session) may never be answered. `None` for a bot, which always answers.
    until: Option<i64>,
}

/// How long a request to an agent that isn't a Codync bot waits for its answer.
const SESSION_WAIT_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Where an answer goes.
enum ReplyTo {
    /// One of this computer's bots, with the request's message in the conversation, and the conversation it asked
    /// from (none: its own chat).
    Bot { id: String, entry: String, origin: Option<String> },
    /// The asker's replies, by the letter's id: the cloud assistant's, or an agent's on this
    /// computer that isn't a bot (`assistant::Asker`).
    Replies,
}

impl Waiting {
    fn insert(&self, id: String, waiter: Waiter) {
        self.all.locked().insert(id, waiter);
    }

    fn take(&self, id: &str) -> Option<Waiter> {
        self.all.locked().remove(id)
    }

    /// The session `key` answers request `id`, naming a bot `named` (its id) or `to` (as typed):
    /// what the request is, checked and, when it ends here, taken and remembered as answered, all
    /// under one lock, so two copies of an answer (or one during an expiry) can't both miss it.
    /// `alive`: whether the bot that asked is still there to take an answer.
    fn answer(&self, id: &str, key: &str, named: &str, to: &str, alive: impl FnOnce(&str) -> bool) -> Answer {
        let mut all = self.all.locked();
        let Some(w) = all.get(id) else {
            let ended = self.ended.locked();
            return match ended.iter().find(|(k, i, _)| k == key && i == id) {
                None => Answer::Unknown,
                Some((.., None)) => Answer::Ended(false),
                // A retry counts as delivered only to the bot it went to.
                Some((.., Some(usable))) if usable[0] != named && !usable.iter().any(|n| n == to) => {
                    Answer::WrongBot(usable[0].clone())
                }
                Some(_) => Answer::Ended(true),
            };
        };
        let (asker, signed) = match (&w.session, &w.to) {
            (Some((k, signed, _)), ReplyTo::Bot { id, .. }) if k == key => (id, signed),
            (Some(_), _) => return Answer::OtherSession,
            (None, _) => return Answer::Unknown,
        };
        // By the bot's id, its address now, or the one its letter was signed with (it may have
        // been renamed since).
        if named != asker && to != signed {
            return Answer::WrongBot(asker.clone());
        }
        let gone = !alive(asker);
        let answered = (!gone).then(|| vec![asker.clone(), signed.clone(), to.to_owned()]);
        let waiter = all.remove(id).expect("found above, under the same lock");
        self.mark_ended(key, id, answered);
        if gone { Answer::Ended(false) } else { Answer::Ends(waiter) }
    }

    /// The request `id`, taken when it went to the session `key` (`None`: to another computer).
    fn take_for(&self, id: &str, key: Option<&str>) -> Option<Waiter> {
        let mut all = self.all.locked();
        let fits = all.get(id).is_some_and(|w| w.session.as_ref().map(|(k, ..)| k.as_str()) == key);
        fits.then(|| all.remove(id)).flatten()
    }

    /// Request `id` to the session `key` ended, answered or not. Called with `all` locked.
    fn mark_ended(&self, key: &str, id: &str, answered: Option<Vec<String>>) {
        let mut ended = self.ended.locked();
        ended.push_back((key.to_owned(), id.to_owned(), answered));
        if ended.len() > ANSWERED_KEPT {
            ended.pop_front();
        }
    }

    /// Request `id` stops waiting at `until`.
    fn wait_until(&self, id: &str, until: Option<i64>) {
        if let Some(w) = self.all.locked().get_mut(id) {
            w.until = until;
        }
    }

    /// The requests whose wait is over, taken.
    fn expired(&self, now: i64) -> Vec<(String, Waiter)> {
        let mut all = self.all.locked();
        let over: Vec<String> =
            all.iter().filter(|(_, w)| w.until.is_some_and(|until| until <= now)).map(|(id, _)| id.clone()).collect();
        let taken: Vec<(String, Waiter)> = over.into_iter().filter_map(|id| all.remove(&id).map(|w| (id, w))).collect();
        for (id, w) in &taken {
            if let Some((key, ..)) = &w.session {
                self.mark_ended(key, id, None);
            }
        }
        taken
    }
}

/// What an answer from a session here is to (`Waiting::answer`).
enum Answer {
    /// The request it ends, now taken.
    Ends(Waiter),
    /// A request to it that ended lately: answered (a retry), or not (it expired).
    Ended(bool),
    /// A request to another session.
    OtherSession,
    /// Its own request, but the bot it names (a mix-up) isn't the one that asked, which is this.
    WrongBot(String),
    Unknown,
}

/// Ends requests whose wait ran out, every hour, so one to a session that never answers doesn't
/// wait on in the asker's chat until the next request comes.
pub(crate) async fn expire_loop(hub: Arc<Hub>) {
    let mut timer = tokio::time::interval(std::time::Duration::from_hours(1));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        expire(&hub);
    }
}

/// Ends the requests that waited their full time for an agent that never answered, as failed.
fn expire(hub: &Hub) {
    for (id, waiter) in hub.waiting.expired(crate::store::now_ms()) {
        let why = "No answer within a week: it never read or answered this.";
        if let Some((_, _, kind)) = &waiter.session {
            crate::analytics::network_session(hub, crate::analytics::SessionAction::Expired, *kind);
        }
        let hops = waiter.hops;
        replied(hub, &id, waiter, why, Some(RequestStatus::Failed), hops, codync_network::Access::Allow);
    }
}

/// When a request to `to` stops waiting: never for a Codync bot.
fn wait_until(hub: &Hub, to: &Target) -> Option<i64> {
    (!offers_bot(hub, to)).then(|| crate::store::now_ms() + SESSION_WAIT_MS)
}

/// Where the outcome of a request from another computer goes.
pub(crate) struct Return {
    /// The network the request came through (`network::Slot::id`).
    network: String,
    to: Address,
    request: String,
    /// The answering bot's address name when the request came.
    from: String,
}

/// The letters that reach this computer's bots.
pub async fn listen(hub: Arc<Hub>, network: String, mut inbox: mpsc::Receiver<Message>) {
    while let Some(m) = inbox.recv().await {
        if let Err(error) = take(&hub, &network, &m) {
            tracing::warn!(error = format!("{error:#}"), "couldn't take a letter from another computer");
            crate::analytics::network_failed(&hub, NetworkStage::Receive);
        }
    }
}

fn take(hub: &Arc<Hub>, network: &str, m: &Message) -> Result<()> {
    if let Some((id, waiter)) = m.reply_to.as_deref().and_then(|id| Some((id, hub.waiting.take_for(id, None)?))) {
        let status = m.meta.as_ref().and_then(|meta| serde_json::from_value(meta["codync"].clone()).ok());
        let from = hub.network.address_text(&Target { network: network.to_owned(), address: m.from.clone() });
        hold_answer(hub, &waiter, &from, m.access)?;
        // The stored count is the sender's chain. An approved letter is stamped 1, so its reply
        // comes back near 1 and must not reset that chain. An ordinary reply can be ahead of the
        // stored count: a session answer leaves the count unset and the network stamps the
        // request's count plus one. Keep whichever is higher.
        let hops = waiter.hops.max(m.hops);
        replied(hub, id, waiter, &m.body, status, hops, m.access);
        return Ok(());
    }
    let back = Return { network: network.to_owned(), to: m.from.clone(), request: m.id.clone(), from: m.to.clone() };
    if let Some(session) = hub.network.sessions.by_address(&hub.store, &m.to) {
        return to_session(hub, &session, m, &back);
    }
    let target = hub.network.bot_for(&m.to).ok_or_else(|| anyhow!("no bot called {} here", m.to));
    let target = target.and_then(|bot| visible_bot(hub, &bot)).and_then(|bot| {
        // A cloud assistant asking through another computer: this one's rows for it decide too, and the stricter of
        // those and the sending computer's row holds the bot's work.
        if m.from.agent == super::assistant::HANDLE && m.reply_to.is_none() {
            let cloud = super::assistant::letter_access(hub, cloud_client(m), &[&m.to], Some(&bot))?;
            return Ok((bot, crate::access::stricter(m.access, cloud)));
        }
        Ok((bot, m.access))
    });
    match target {
        // A note, or a reply this computer no longer waits for (it restarted): the chat shows it.
        Ok((target, _)) if !m.wake || m.reply_to.is_some() => {
            note(hub, network, &target, m);
            Ok(())
        }
        Ok((target, access)) => requested(hub, network, &target, m, access, back),
        // The bot went away after this computer took the request, or it doesn't take the sender's
        // requests: the sender would wait for good.
        Err(error) if m.wake && m.reply_to.is_none() => {
            send_back(hub, &back, format!("Couldn't take it: {error:#}"), RequestStatus::Failed, m.hops);
            Err(error)
        }
        Err(error) => Err(error),
    }
}

/// A letter for a coding agent's session here goes to its mailbox, under its own id: the session
/// answers it (`replyTo`) with a letter of its own, which reaches the sender's waiting request.
fn to_session(hub: &Arc<Hub>, session: &Session, m: &Message, back: &Return) -> Result<()> {
    let request = m.wake && m.reply_to.is_none();
    // A cloud assistant writing through another computer: this one's rows for it decide too.
    // Any `replyTo` here matched none of this computer's requests (`take` ends those first), so
    // it gets no pass.
    if m.from.agent == super::assistant::HANDLE
        && let Err(error) = super::assistant::letter_access(hub, cloud_client(m), &[&session.address], None)
    {
        if request {
            send_back(hub, back, format!("Couldn't take it: {error:#}"), RequestStatus::Failed, m.hops);
        }
        return Err(error);
    }
    // Named with its network while this computer is in several, so the session can answer it.
    let from = hub.network.address_text(&Target { network: back.network.clone(), address: m.from.clone() });
    super::mailbox::post(hub, session, Mail::new(Some(&m.id), &from, &m.body, m.reply_to.as_deref()))?;
    Ok(())
}

/// A session here answers letter `reply_to` from another computer: the answer that says how it
/// ended (`meta`), which that computer takes since it asked, into the asker's chat or mailbox.
pub(super) fn session_answer(
    hub: &Arc<Hub>,
    from: &str,
    to: &Target,
    reply_to: &str,
    body: &str,
) -> impl Future<Output = Result<Sent>> + Send + 'static {
    let ready = hub.network.slot(Some(&to.network)).and_then(|slot| hub.network.send_as(from).map(|()| slot.node));
    let letter = Letter::new(from, to.address.clone(), body)
        .reply_to(reply_to.to_owned())
        .meta(json!({"codync": RequestStatus::Completed}));
    let hub = hub.clone();
    async move { ready?.send(letter).await.inspect_err(|_| crate::analytics::network_failed(&hub, NetworkStage::Reply)) }
}

/// How a bot on another computer is shown: its name and computer, from that network's directory.
fn peer_name(hub: &Hub, network: &str, address: &Address) -> String {
    if address.agent == super::assistant::HANDLE {
        return format!("{} on {}", super::assistant::NAME, address.computer);
    }
    let name = hub.network.slot(Some(network)).ok().and_then(|slot| {
        slot.node
            .directory()
            .into_iter()
            .find(|p| p.name == address.computer)
            .and_then(|p| p.agents.into_iter().find(|a| a.id == address.agent))
            .map(|a| a.name)
    });
    name.map_or_else(|| address.to_string(), |name| format!("{name} on {}", address.computer))
}

/// Who an approval is for: the network and the address together. `ada@desk` is one bot on one network and another
/// bot on another, so an approval for one must not send to the other (`Requests::claim_approved_send`).
pub(super) fn destination_of(to: &Target) -> String {
    format!("{}:{}", to.network, to.address)
}

/// Both `review_or_refuse` and `claim_approved_send` must be given the same string, and it must name the network:
/// the same address on another network is enough to make it a different letter.
#[cfg(test)]
mod destination_tests {
    use super::*;
    use codync_network::Address;

    #[test]
    fn the_destination_names_the_network_and_the_address() {
        let on = |network: &str| Target {
            network: network.into(),
            address: Address { agent: "ada".into(), computer: "desk".into() },
        };
        assert_eq!(destination_of(&on("home")), "home:ada@desk");
        assert_ne!(
            destination_of(&on("home")),
            destination_of(&on("office")),
            "the same address on another network is a different bot"
        );
    }
}

/// One of this computer's bots asks a bot on another computer.
pub(super) async fn message(
    hub: &Arc<Hub>,
    source: &BotConfig,
    turn: &str,
    to: &Target,
    message: &str,
) -> Result<Value> {
    super::check_message(message)?;
    let node = hub.network.slot(Some(&to.network))?.node;
    let from = hub.network.handle_of(&source.id).ok_or_else(|| anyhow!("this bot isn't on the network"))?;
    // Chains on this computer have no hop limit, but between computers the network keeps one: refused here, before
    // a request is opened that sending would fail. An approved retry is the one letter stamped hop 1.
    let chain = super::limit::hops(hub, turn);
    if chain >= codync_network::guard::MAX_HOPS {
        if hub.team.in_control(turn) {
            bail!("message_bot isn't available on a hop-review turn; use the hop-review tools");
        }
        if let Err(why) =
            super::limit::brake(hub, &source.id, turn, super::limit::Via::Message, std::iter::once(source))
        {
            // The brake tripped on this turn's approved retry: give back the permit only when it belongs to the
            // approval wake that is running here. An old wake must not cancel a newer approval's permit.
            hub.team.roll_back_running_approval(turn);
            bail!(why);
        }
        // Review off spends no permit. The place is taken with it, so a full waitingRequests
        // limit keeps the approval. That Limits switch is the queue brake. Hop review is not it.
        //
        // The identity is the network and the address together: the same `name@computer` on two networks is two
        // different bots, so an approval for one must not send to the other.
        let destination = destination_of(to);
        let approved = hub
            .team
            .claim_approved_send_within(
                &source.id,
                turn,
                source.limits.count(crate::store::LimitKey::WaitingRequests),
                source.limits.count(crate::store::LimitKey::BotRounds),
                &destination,
                message,
            )
            .inspect_err(|error| {
                if let Some(full) = error.downcast_ref::<super::requests::Full>() {
                    let properties = serde_json::Map::from_iter([
                        ("queue".into(), json!("sender")),
                        ("limit".into(), json!(full.0)),
                        ("agent".into(), json!(source.backend)),
                    ]);
                    crate::analytics::capture(hub, crate::analytics::Event::BotMessageQueueFull, properties);
                } else if let Some(rounds) = error.downcast_ref::<super::requests::BotRounds>() {
                    let properties = serde_json::Map::from_iter([("limit".into(), json!(rounds.0))]);
                    crate::analytics::capture(hub, crate::analytics::Event::BotRoundsLimited, properties);
                }
            })?;
        match approved {
            super::requests::Claimed::OtherLetter => {
                bail!("this approval is for one refused letter, and this is not that letter")
            }
            super::requests::Claimed::Ready(refusal) => {
                let _held = HeldSend::new(hub, &source.id);
                let properties =
                    serde_json::Map::from_iter([("hops".into(), json!(1)), ("agent".into(), json!(source.backend))]);
                crate::analytics::capture(hub, crate::analytics::Event::BotMessageSent, properties);
                // The letter is stamped 1 so the other computer's guard accepts this one send.
                // The waiter keeps `chain`: the reply must not start the sender again at hop 1.
                let letter = Letter::new(from, to.address.clone(), message).hops(1);
                let origin = super::conversation::at(hub, turn).map(|c| c.id);
                let asker = crate::chat::work::thread_reply::asking(hub, turn);
                return send(
                    hub,
                    &node,
                    source,
                    to,
                    letter,
                    Asking { turn, origin, asker },
                    ReplyOf { chain_hops: hops_to_restore(true, chain, 1), unsent: Some((turn, refusal)) },
                )
                .await;
            }
            super::requests::Claimed::None => {}
        }
        return super::review_or_refuse(
            hub,
            source,
            turn,
            &peer_name(hub, &to.network, &to.address),
            message,
            chain,
            &destination,
        );
    }
    let origin = super::conversation::at(hub, turn).map(|c| c.id);
    let hops = super::reserve(hub, source, turn, None)?;
    let _held = HeldSend::new(hub, &source.id);
    // ponytail: the slot covers sending only; the other computer bounds the work it takes on.
    let letter = Letter::new(from, to.address.clone(), message).hops(hops);
    let asker = crate::chat::work::thread_reply::asking(hub, turn);
    send(hub, &node, source, to, letter, Asking { turn, origin, asker }, ReplyOf { chain_hops: hops, unsent: None })
        .await
}

/// Hop count a reply must put the sender back on.
/// An approved letter is stamped 1 so the other computer accepts it. The sender's chain stays `chain`.
fn hops_to_restore(approved: bool, chain: u8, stamped: u8) -> u8 {
    if approved { chain } else { stamped }
}

/// Gives a remote send's queue place back when the send future is dropped, including a cancellation
/// during `send`.
struct HeldSend {
    hub: Arc<Hub>,
    sender: String,
}

impl HeldSend {
    fn new(hub: &Arc<Hub>, sender: &str) -> Self {
        Self { hub: hub.clone(), sender: sender.to_owned() }
    }
}

impl Drop for HeldSend {
    fn drop(&mut self) {
        self.hub.team.release_message(&self.sender);
    }
}

/// What the letter's reply needs when it comes back.
struct ReplyOf<'a> {
    /// The sender's chain, kept for the reply. Not the hop stamp on the letter.
    chain_hops: u8,
    /// Set only for an approved letter: `(turn, refusal)`. The permit is already spent. If the
    /// notice cannot be saved, nothing has been handed to the network, so the permit goes back.
    /// A later send error does not: the letter may already have gone.
    unsent: Option<(&'a str, u64)>,
}

async fn send(
    hub: &Arc<Hub>,
    node: &Node,
    source: &BotConfig,
    to: &Target,
    letter: Letter,
    asking: Asking<'_>,
    reply_of: ReplyOf<'_>,
) -> Result<Value> {
    let Asking { turn, origin, asker } = asking;
    // A thread waits only for a Codync bot, which always answers; an agent's session may never.
    let waits = asker.is_some() && offers_bot(hub, to);
    let (id, address, computer) = (letter.id.clone(), hub.network.address_text(to), letter.to.computer.clone());
    let peer = peer_name(hub, &to.network, &letter.to);
    expire(hub);
    let asked = Asked { source, id: &id, address: &address, peer: &peer, body: &letter.body, origin, asker };
    let entry = match open_request(hub, asked, None, letter.hops, reply_of.chain_hops) {
        Ok(entry) => entry,
        Err(error) => {
            if let Some((turn, refusal)) = reply_of.unsent {
                hub.team.restore_unsent_permit(turn, refusal);
            }
            return Err(error);
        }
    };
    hub.waiting.wait_until(&id, wait_until(hub, to));
    // Before it goes out: an answer can come before the send returns.
    if waits {
        crate::chat::work::thread_reply::sent(hub, turn, &id);
    }
    let said = match node.send(letter).await {
        Ok(Sent::Delivered) => {
            super::conversation::started(hub, &entry);
            format!("Queued on {computer}.")
        }
        Ok(Sent::Queued) => format!("{computer} is away; it gets this when it's back (within a day)."),
        Err(error) => {
            crate::analytics::network_failed(hub, NetworkStage::Send);
            crate::chat::work::thread_reply::closed(hub, turn, &id);
            return Err(fail_request(hub, &id, &entry, error));
        }
    };
    Ok(json!({
        "requestId": id, "botId": address, "name": peer, "status": RequestStatus::Queued,
        "note": format!("{said} The reply comes back to you as a new turn where you asked: don't wait or poll for it."),
    }))
}

/// Where a request to another computer was asked from: the running turn, the conversation, the thread.
struct Asking<'a> {
    turn: &'a str,
    origin: Option<String>,
    asker: Option<Asker>,
}

/// A request one of this computer's bots sends to an agent that isn't one of them.
struct Asked<'a> {
    source: &'a BotConfig,
    id: &'a str,
    address: &'a str,
    /// How the recipient is shown.
    peer: &'a str,
    body: &'a str,
    /// The conversation it asked from.
    origin: Option<String>,
    /// The thread that asked, where the answer goes (`work::thread_reply`).
    asker: Option<Asker>,
}

/// Opens `asked`: its message in the bot's conversation with that agent, and the waiter its answer ends. `session`:
/// the session here it goes to, and the address the letter is signed with. Returns the message's entry id.
fn open_request(
    hub: &Hub,
    asked: Asked<'_>,
    session: Option<(&Session, String)>,
    hops: u8,
    chain_hops: u8,
) -> Result<String> {
    let Asked { source, id, address, peer, body, origin, asker } = asked;
    let other = Side::Peer { id: address, name: peer };
    let conversation = super::conversation::between(hub, source, other)?;
    let new = super::conversation::New {
        id,
        from: Side::Bot(source),
        to: other,
        text: body,
        hops,
        level: codync_network::Access::Allow,
        origin: origin.as_deref(),
        asker: asker.as_ref(),
    };
    let entry = super::conversation::open(hub, &conversation.id, &new)?;
    let to = ReplyTo::Bot { id: source.id.clone(), entry: entry.clone(), origin };
    // A session may never answer: its request stops waiting after a while.
    let until = session.is_some().then(|| crate::store::now_ms() + SESSION_WAIT_MS);
    // The waiter keeps the sender's chain, not the letter's stamp: an approved letter is stamped 1,
    // and its reply must not reset the chain it was approved for.
    let session = session.map(|(to, signed)| (to.key.clone(), signed, to.kind));
    let waiter = Waiter {
        to,
        quote: truncate(body, REQUEST_QUOTE_BYTES),
        peer: peer.to_owned(),
        session,
        hops: chain_hops,
        until,
    };
    hub.waiting.insert(id.to_owned(), waiter);
    Ok(entry)
}

/// Request `id` couldn't go: it waits no more and ends failed.
fn fail_request(hub: &Hub, id: &str, entry: &str, error: anyhow::Error) -> anyhow::Error {
    hub.waiting.take(id);
    super::conversation::finish(hub, entry, &End::Failed(&format!("{error:#}")), false);
    error
}

/// Cancels the requests in `conversation` that wait on another computer or a session here: their askers hear so,
/// and an answer that comes later finds nothing to end.
pub(super) fn cancel_in(hub: &Hub, conversation: &str) {
    let gone: Vec<(String, Waiter)> = {
        let mut all = hub.waiting.all.locked();
        let ids: Vec<String> = all
            .iter()
            .filter(|(_, w)| {
                matches!(&w.to, ReplyTo::Bot { entry, .. }
                    if hub.store.entry(entry).is_some_and(|e| e.bot_id == conversation))
            })
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter().filter_map(|id| all.remove(&id).map(|w| (id, w))).collect()
    };
    for (id, waiter) in gone {
        if let Some((key, ..)) = &waiter.session {
            hub.waiting.mark_ended(key, &id, None);
        }
        let hops = waiter.hops;
        replied(hub, &id, waiter, "", Some(RequestStatus::Cancelled), hops, codync_network::Access::Allow);
    }
}

/// Whether a request `bot` sent from `conversation` to an agent that isn't a bot here is still waiting.
pub(super) fn sent_from(hub: &Hub, bot: &str, conversation: &str) -> bool {
    hub.waiting.all.locked().values().any(
        |w| matches!(&w.to, ReplyTo::Bot { id, origin, .. } if id == bot && origin.as_deref() == Some(conversation)),
    )
}

/// One of this computer's bots asks a coding agent's session here: the letter waits in its mailbox,
/// and the session's answer (`replyTo` = the request's id) comes back as the bot's reply turn.
pub(super) fn to_local_session(
    hub: &Arc<Hub>,
    source: &BotConfig,
    turn: &str,
    to: &Session,
    message: &str,
) -> Result<Value> {
    super::check_message(message)?;
    let origin = super::conversation::at(hub, turn).map(|c| c.id);
    // Checked like any request (turn, usage brake); the slot goes back at once, since a session may never answer.
    let hops = super::reserve(hub, source, turn, None)?;
    hub.team.release_message(&source.id);
    let id = uuid::Uuid::new_v4().to_string();
    // ponytail: kept in memory like a request to another computer; a host restart forgets it, and
    // the session's answer then reaches the bot as a new request.
    // Signed with the bot's id, which no rename or restart changes, so an answer always finds it.
    let from = source.id.clone();
    let session = Some((to, from.clone()));
    // Either failure is the store refusing a write: one category, `ask_failed`.
    let failed = || crate::analytics::network_session(hub, crate::analytics::SessionAction::AskFailed, to.kind);
    // A session may never answer, so a thread doesn't wait for it; an answer that comes still goes to it.
    let asker = crate::chat::work::thread_reply::asking(hub, turn);
    let asked = Asked { source, id: &id, address: &to.address, peer: &to.address, body: message, origin, asker };
    let entry = open_request(hub, asked, session, hops, hops).inspect_err(|_| failed())?;
    if let Err(error) = super::mailbox::post(hub, to, Mail::new(Some(&id), &from, message, None)) {
        failed();
        return Err(fail_request(hub, &id, &entry, error));
    }
    crate::analytics::network_session(hub, crate::analytics::SessionAction::Asked, to.kind);
    super::conversation::started(hub, &entry);
    Ok(json!({
        "requestId": id, "botId": to.address, "status": RequestStatus::Queued,
        "note": "Left in that coding agent's inbox: it reads its mail itself, so an answer may take a while or not come. If it answers, the reply comes back to you as a new turn where you asked: don't wait or poll for it.",
    }))
}

/// A session here answers `reply_to`: when that is a bot's request to it, the bot gets the answer
/// as its reply turn. False when it isn't one.
pub(super) fn session_replied(hub: &Hub, session: &Session, reply_to: &str, to: &str, body: &str) -> Result<bool> {
    // A botId naming another bot is a mix-up to correct.
    let named = match hub.network.recipient(to) {
        Ok(crate::network::Recipient::Here(bot)) => bot,
        _ => to.to_owned(),
    };
    // Still there, hidden or not: a hidden bot still runs and takes its replies.
    let alive = |bot: &str| hub.store.bot(bot).ok().flatten().is_some();
    let waiter = match hub.waiting.answer(reply_to, &session.key, &named, to, alive) {
        Answer::Ends(waiter) => waiter,
        // Sent again after it went through (a retry): delivered already, not a new request.
        Answer::Ended(true) => return Ok(true),
        Answer::Ended(false) => anyhow::bail!(
            "request {reply_to} is closed (it waited a week unanswered, or the bot that asked is gone): your answer wasn't delivered"
        ),
        Answer::OtherSession => {
            anyhow::bail!("letter {reply_to} went to another session: only that session can answer it")
        }
        Answer::WrongBot(asker) => {
            let handle = hub.network.handle_of(&asker).unwrap_or(asker);
            anyhow::bail!("letter {reply_to} came from {handle}: answer it with botId {handle}");
        }
        Answer::Unknown => return Ok(false),
    };
    let hops = waiter.hops;
    replied(hub, reply_to, waiter, body, None, hops, codync_network::Access::Allow);
    crate::analytics::network_session(hub, crate::analytics::SessionAction::Answered, session.kind);
    Ok(true)
}

/// Letters the full mailbox of the session `key` dropped unread: a bot's request to that session
/// among them ends, as failed (a letter from another computer keeps its sender's id, which may
/// name an unrelated request here, so only one made for this mailbox counts).
pub(super) fn dropped_unread(hub: &Hub, to: &Session, ids: &[String]) {
    for id in ids {
        if let Some(waiter) = hub.waiting.take_for(id, Some(&to.key)) {
            crate::analytics::network_session(hub, crate::analytics::SessionAction::Dropped, to.kind);
            let hops = waiter.hops;
            let why = "The session's inbox was full, so this letter was dropped unread.";
            replied(hub, id, waiter, why, Some(RequestStatus::Failed), hops, codync_network::Access::Allow);
        }
    }
}

/// The cloud assistant, or an agent on this computer that isn't a bot, asks a bot on another
/// computer: `asker` is whose replies the outcome waits in, `from` the address name it signs with.
/// Returns the request's id (the letter's) and how the bot is shown, at once: the letter goes in
/// the background.
pub(super) fn ask_for_replies(
    hub: &Arc<Hub>,
    asker: &str,
    mailbox: &str,
    from: &str,
    to: &Target,
    message: &str,
    meta: Option<Value>,
) -> Result<(String, String)> {
    let node = hub.network.slot(Some(&to.network))?.node;
    hub.network.send_as(from)?;
    let letter = Letter::new(from, to.address.clone(), message);
    let letter = match meta {
        Some(meta) => letter.meta(meta),
        None => letter,
    };
    let (id, peer) = (letter.id.clone(), peer_name(hub, &to.network, &to.address));
    // Kept before the letter goes, so an outcome as quick as a refusal finds them: the route first,
    // so the reply record that may push out older ones (and their routes) never outlives its own.
    expire(hub);
    awaits_in_replies(hub, &id, &peer, message, wait_until(hub, to));
    let reply = super::assistant::Reply::queued(asker, mailbox, &id, &peer, &hub.network.address_text(to), message);
    // Refused before the letter goes when there's no room to track its reply.
    if let Err(error) = keep_reply(hub, if offers_bot(hub, to) { reply } else { reply.unlimited() }) {
        hub.waiting.take(&id);
        return Err(error);
    }
    let (hub, request) = (hub.clone(), id.clone());
    tokio::spawn(async move {
        match node.send(letter).await {
            Ok(Sent::Delivered) => hub.assistant.started(&request),
            Ok(Sent::Queued) => {}
            Err(error) => {
                hub.waiting.take(&request);
                crate::analytics::network_failed(&hub, NetworkStage::Send);
                super::assistant::answered(&hub, &request, Err(format!("{error:#}")));
            }
        }
    });
    Ok((id, peer))
}

/// Whether `to` is a Codync bot there (as far as this computer heard), which always answers.
pub(super) fn offers_bot(hub: &Hub, to: &Target) -> bool {
    let Ok(slot) = hub.network.slot(Some(&to.network)) else { return true };
    let peer = slot.node.directory().into_iter().find(|p| p.name == to.address.computer);
    let agent = peer.and_then(|p| p.agents.into_iter().find(|a| a.id == to.address.agent));
    agent.is_none_or(|a| a.kind == AgentKind::Codync)
}

/// Keeps `reply` in its asker's replies, ending the routes of the running requests it pushes out.
pub(super) fn keep_reply(hub: &Hub, reply: super::assistant::Reply) -> Result<()> {
    let forgotten = hub.assistant.add(reply).ok_or_else(|| {
        anyhow!("too many requests are still running on this computer to track another: try again later")
    })?;
    for forgotten in forgotten {
        hub.waiting.take(&forgotten);
    }
    Ok(())
}

/// The computer changed its account: the cloud assistants' requests are forgotten with their waits, so no reply of
/// the old account's lands in a mailbox of the next one's (`remote::assistants::forget_account`).
pub fn forget_cloud_requests(hub: &Hub) {
    let clouds: Vec<String> = hub.network.sessions.clouds(&hub.store).into_iter().map(|s| s.key).collect();
    for request in hub.assistant.forget(|mailbox| clouds.iter().any(|c| c == mailbox)) {
        hub.waiting.take(&request);
    }
}

/// The answer to letter `id` goes to its asker's replies.
/// `until`: when it stops waiting (`wait_until`).
pub(super) fn awaits_in_replies(hub: &Hub, id: &str, peer: &str, message: &str, until: Option<i64>) {
    let quote = truncate(message, REQUEST_QUOTE_BYTES);
    hub.waiting.insert(
        id.to_owned(),
        Waiter { to: ReplyTo::Replies, quote, peer: peer.to_owned(), session: None, hops: 0, until },
    );
}

/// Which cloud assistant a letter signed `cloud-assistant` is from (`meta.cloud.client`); none from an older computer.
fn cloud_client(m: &Message) -> Option<&str> {
    m.meta.as_ref().and_then(|meta| meta["cloud"]["client"].as_str())
}

/// `from`'s answer goes into the conversation the request is in, and its reply turn into the one the bot asked from
/// (another, when it asked a third bot from there): turns in both are held as it came in.
fn hold_answer(hub: &Hub, waiter: &Waiter, from: &str, access: codync_network::Access) -> Result<()> {
    let ReplyTo::Bot { entry, origin, .. } = &waiter.to else { return Ok(()) };
    let asked_in = hub.store.entry(entry).map(|e| e.bot_id);
    let origin = origin.clone().filter(|id| super::conversation::get(&hub.store, id).is_some());
    for conversation in asked_in.into_iter().chain(origin) {
        super::conversation::hold(&hub.store, &conversation, from, access)?;
    }
    Ok(())
}

/// A bot on another computer (or any agent there) asks one of this computer's bots, at `access`.
fn requested(
    hub: &Arc<Hub>,
    network: &str,
    target: &BotConfig,
    m: &Message,
    access: codync_network::Access,
    back: Return,
) -> Result<()> {
    let peer = peer_name(hub, network, &m.from);
    let from = hub.network.address_text(&Target { network: network.to_owned(), address: m.from.clone() });
    let mut lifetime = MessageLifetime::new(hub, &m.id, &m.body, Back::Remote(back), &target.name, m.hops);
    let other = Side::Peer { id: &from, name: &peer };
    let conversation = super::conversation::between(hub, target, other)?;
    super::conversation::hold(&hub.store, &conversation.id, &from, access)?;
    let new = super::conversation::New {
        id: &m.id,
        from: other,
        to: Side::Bot(target),
        text: &m.body,
        hops: m.hops,
        level: codync_network::Access::Allow,
        origin: None,
        asker: None,
    };
    lifetime.entry = Some(super::conversation::open(hub, &conversation.id, &new)?);
    let who = format!("{peer}, an agent on another of the user's computers,");
    let prompt = request_prompt(&who, &peer, &from, &m.id, access, &m.body);
    lifetime.deliver(&target.id, &conversation.id, access, prompt)
}

/// A letter that starts no turn: the bot's chat shows it.
fn note(hub: &Hub, network: &str, target: &BotConfig, m: &Message) {
    let peer = peer_name(hub, network, &m.from);
    let heading = format!("Note from {peer}");
    hub.add_entry(
        &Lane::main(&target.id),
        EntryKind::Notice,
        hub.store.max_turn(&target.id),
        &json!({"text": format!("{heading}\n{}", m.body), "heading": heading, "style": "info"}),
    );
}

/// The outcome of a request from another computer goes back to the agent that sent it.
pub(super) fn answer(hub: &Arc<Hub>, to: &Return, outcome: &std::result::Result<String, String>, hops: u8) {
    match outcome {
        Ok(reply) => send_back(hub, to, reply.clone(), RequestStatus::Completed, hops),
        Err(detail) => send_back(hub, to, format!("Couldn't finish: {detail}"), RequestStatus::Failed, hops),
    }
}

pub(super) fn cancelled(hub: &Arc<Hub>, to: &Return, hops: u8) {
    send_back(hub, to, STOPPED.to_owned(), RequestStatus::Cancelled, hops);
}

fn send_back(hub: &Arc<Hub>, to: &Return, mut body: String, status: RequestStatus, hops: u8) {
    let Ok(slot) = hub.network.slot(Some(&to.network)) else { return };
    let (node, hub) = (slot.node, hub.clone());
    if body.trim().is_empty() {
        body = "(no reply)".into();
    }
    let letter = Letter::new(to.from.clone(), to.to.clone(), truncate(&body, codync_network::MAX_BODY))
        .reply_to(to.request.clone())
        .hops(hops)
        .meta(json!({"codync": status}));
    tokio::spawn(async move {
        if let Err(error) = node.send(letter).await {
            tracing::warn!(error = format!("{error:#}"), "couldn't send a reply to another computer");
            crate::analytics::network_failed(&hub, NetworkStage::Reply);
        }
    });
}

/// The outcome of a request this computer's bot sent: it ends and the sender gets a reply turn where it asked, also
/// when the other side's user stopped the work.
fn replied(
    hub: &Hub,
    id: &str,
    waiter: Waiter,
    body: &str,
    status: Option<RequestStatus>,
    hops: u8,
    access: codync_network::Access,
) {
    let peer = &waiter.peer;
    let ReplyTo::Bot { id: sender, entry, origin } = waiter.to else {
        match status {
            Some(RequestStatus::Cancelled) => super::assistant::cancelled(hub, id),
            Some(RequestStatus::Failed) => super::assistant::answered(hub, id, Err(body.to_owned())),
            _ => super::assistant::answered(hub, id, Ok(truncate(body, MAX_MESSAGE_BYTES))),
        }
        return;
    };
    let outcome = match status {
        Some(RequestStatus::Cancelled) => {
            let detail = format!("{peer} was stopped before finishing. Partial work may have happened.");
            super::conversation::finish(hub, &entry, &End::Cancelled(&detail), false);
            Err(detail)
        }
        Some(RequestStatus::Failed) => {
            super::conversation::finish(hub, &entry, &End::Failed(body), false);
            Err(body.to_owned())
        }
        // A reply, also from an agent that isn't a Codync bot (it sends no `meta`).
        _ => {
            let text = truncate(body, MAX_MESSAGE_BYTES);
            super::conversation::finish(hub, &entry, &End::Replied { text: &text, shown: false }, false);
            Ok(text)
        }
    };
    let reply = BotReply {
        request_id: id.to_owned(),
        quote: waiter.quote,
        from_name: peer.clone(),
        outcome,
        hops,
        hold: super::Hold::all(access),
        entry: None,
    };
    let asker = super::conversation::asker(hub, &entry);
    super::send_reply(hub, &sender, origin.as_deref(), asker.as_ref(), reply);
}

#[cfg(test)]
mod waiting_tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    #[tokio::test]
    async fn an_answer_holds_the_conversation_it_goes_back_to_as_well() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let side = Side::Bot(&b);
        let from_here = super::super::conversation::between(&hub, &a, side).expect("made").id;
        let origin = Some(from_here.clone());
        let asked =
            Asked { source: &a, id: "r1", address: "rev@laptop", peer: "Rev", body: "look", origin, asker: None };
        let entry = open_request(&hub, asked, None, 0, 0).expect("asked");
        let waiter = hub.waiting.take("r1").expect("waiting");
        hold_answer(&hub, &waiter, "rev@laptop", codync_network::Access::Ask).expect("held");
        let asked_in = hub.store.entry(&entry).expect("there").bot_id;
        for conversation in [asked_in, from_here] {
            let held = super::super::conversation::ceiling(&hub.store, &conversation);
            assert_eq!(held, codync_network::Access::Ask);
        }
    }

    #[tokio::test]
    async fn stop_in_a_conversation_ends_the_request_that_left_this_computer() {
        let hub = hub();
        let source = bot("a", "Ada", "/tmp");
        hub.store.save_bot(&source).expect("saved");
        let asked = Asked {
            source: &source,
            id: "r1",
            address: "rev@laptop",
            peer: "Rev",
            body: "look",
            origin: None,
            asker: None,
        };
        let entry = open_request(&hub, asked, None, 0, 0).expect("asked");
        let conversation = hub.store.entry(&entry).expect("there").bot_id;
        super::super::conversation::cancel(&hub, &conversation);
        assert!(hub.waiting.take("r1").is_none(), "a late answer finds nothing to end");
        let request = hub.store.entry(&entry).expect("there").data;
        assert_eq!(request["request"]["status"], "cancelled");
    }

    #[test]
    fn only_a_wait_that_is_over_is_taken() {
        let waiting = Waiting::default();
        let waiter = |until| Waiter {
            to: ReplyTo::Replies,
            quote: String::new(),
            peer: "x".into(),
            session: None,
            hops: 0,
            until,
        };
        waiting.insert("bot".into(), waiter(None));
        waiting.insert("session".into(), waiter(Some(100)));
        assert!(waiting.expired(99).is_empty());
        let over: Vec<String> = waiting.expired(100).into_iter().map(|(id, _)| id).collect();
        assert_eq!(over, ["session"]);
        assert!(waiting.take("bot").is_some(), "a bot's request waits for good");
        waiting.mark_ended("codex:t", "late", None);
        waiting.mark_ended("codex:t", "done", Some(vec!["b".into(), "b".into(), "reviewer".into()]));
        assert!(
            matches!(waiting.answer("done", "codex:t", "x", "reviewer", |_| true), Answer::Ended(true)),
            "the name it used"
        );
        assert!(
            matches!(waiting.answer("done", "codex:t", "other", "other", |_| true), Answer::WrongBot(_)),
            "a retry naming another bot isn't confirmed"
        );
        let ended = |key, id| match waiting.answer(id, key, "b", "b", |_| true) {
            Answer::Ended(answered) => Some(answered),
            _ => None,
        };
        assert_eq!(ended("codex:t", "late"), Some(false), "a late answer is refused");
        assert_eq!(ended("codex:t", "done"), Some(true), "a retry is delivered already");
        assert_eq!(ended("codex:u", "done"), None);
        // The bot that asked is gone: the answer isn't taken as delivered, now or on a retry.
        let to_bot = Waiter {
            to: ReplyTo::Bot { id: "b".into(), entry: "e".into(), origin: None },
            quote: String::new(),
            peer: "x".into(),
            session: Some(("codex:t".into(), "b".into(), AgentKind::Codex)),
            hops: 0,
            until: None,
        };
        waiting.insert("gone".into(), to_bot);
        assert!(matches!(waiting.answer("gone", "codex:t", "b", "b", |_| false), Answer::Ended(false)));
        assert_eq!(ended("codex:t", "gone"), Some(false));
    }

    #[test]
    fn an_approved_stamp_does_not_replace_the_senders_chain() {
        assert_eq!(hops_to_restore(true, 8, 1), 8);
        assert_eq!(hops_to_restore(false, 3, 4), 4);
    }
}

/// A reply whose letter is stamped hop 1 must put the sender back on the chain it actually had.
#[cfg(test)]
mod reply_restore_tests {
    use super::*;
    use crate::agent::bot::Cmd;
    use crate::hub::Hub;
    use crate::store::Store;
    use codync_network::{Access, Address, Message};

    fn received_reply_hops(stored_hops: u8, incoming_hops: u8, request_text: &str) -> u8 {
        let dir = std::env::temp_dir().join(format!("codync-hop-reply-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Arc::new(Hub::new(
            store,
            "hop-reply".into(),
            crate::remote::identity::Identity::load_or_create(&dir).unwrap(),
            "test".into(),
            0,
        ));
        let source: BotConfig =
            serde_json::from_value(json!({"id": "a", "name": "a", "backend": "claude", "cwd": &dir})).unwrap();
        hub.store.save_bot(&source).unwrap();
        let mut rx = hub.attach_bot_for_test("a");
        let letter_id = uuid::Uuid::new_v4().to_string();
        let asked = Asked {
            source: &source,
            id: &letter_id,
            address: "other@desk",
            peer: "Other on desk",
            body: request_text,
            origin: None,
            asker: None,
        };
        open_request(&hub, asked, None, 0, stored_hops).unwrap();
        let message = Message {
            id: uuid::Uuid::new_v4().to_string(),
            from: Address { agent: "other".into(), computer: "desk".into() },
            to: "a".into(),
            body: "done".into(),
            wake: true,
            reply_to: Some(letter_id),
            hops: incoming_hops,
            meta: Some(json!({"codync": "completed"})),
            access: Access::Allow,
        };
        take(&hub, "net", &message).unwrap();
        let hops = match rx.try_recv().expect("the reply reaches the sender") {
            Cmd::BotReply(reply) => reply.hops(),
            _ => panic!("the reply should come back as a bot reply"),
        };
        std::fs::remove_dir_all(&dir).unwrap();
        hops
    }

    #[tokio::test]
    async fn a_hop_1_reply_restores_the_senders_chain() {
        let hops = received_reply_hops(8, 1, "the refused letter");
        assert_eq!(hops, 8, "a hops(1) stamp on the reply must not reset the sender's chain");
    }

    /// A session answer leaves its hop count unset. The network then stamps the request's count plus one.
    /// That handoff has to reach the sender. Keeping only the stored count would let another send after the
    /// reply had already arrived at 8.
    #[tokio::test]
    async fn an_ordinary_reply_keeps_a_higher_incoming_count() {
        let hops = received_reply_hops(7, 8, "the next letter");
        assert_eq!(hops, 8, "a reply stamped one past the request counts that handoff");
    }
}
