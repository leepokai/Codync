//! Bot messages to and from the user's other computers, over codync-network. A request is a
//! letter to a bot's address (`reviewer@desk`); its outcome is a letter back that names the
//! request in `reply_to`, with `meta.codync` saying how it ended. Agents that aren't Codync bots
//! (a Claude Code session, a terminal) use the same letters, and a bot's request to a session on
//! this computer waits here too, for that session's answer.

use super::{
    Back, BotReply, End, Hold, MAX_MESSAGE_BYTES, MessageLifetime, REQUEST_QUOTE_BYTES, RequestStatus, STOPPED, Side,
    request_prompt, visible_bot,
};
use crate::LockExt;
use crate::analytics::NetworkStage;
use crate::chat::work::thread_reply::Asker;
use crate::hub::Hub;
use crate::network::Target;
use crate::network::sessions::{Mail, Session};
use crate::store::{BotConfig, EntryKind, Lane, PeerRule};
use anyhow::{Result, anyhow};
use codync_agent::acp::truncate;
use codync_network::{Access, AgentKind};
use codync_network::{Address, Letter, Message, Node, Refused, Sent, Went};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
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
    /// Requests whose letter Stop took back before it went, newest kept: an answer to one means it went after all.
    taken_back: Mutex<std::collections::VecDeque<String>>,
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
    /// What its agent reads it with: what is asked in the same conversation of a Codync bot (its id), and all that this
    /// computer asks of any other agent (a session's key, the address of one elsewhere).
    read_with: String,
    /// When it was asked (Unix ms).
    asked_at: i64,
    /// The level of what others had said to whoever asked it (`conversation::Record::others`).
    others: Access,
    /// The level of what they had said to whoever asked what its agent reads with it ([`Waiting::insert`]).
    beside: Access,
}

/// How long a request to an agent that isn't a Codync bot waits for its answer.
const SESSION_WAIT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// How often an answer that waits for its asker's computer is looked after ([`follow`]).
const FOLLOWED_EVERY: Duration = Duration::from_secs(5);
/// Where a question back was asked from ([`asked_in`]): the very conversation it goes to.
const HERE: &str = "here";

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
    /// Request `id` waits from now on. The answer to each of those its agent reads together may repeat what others had
    /// said to whoever asked another ([`held_answer`]).
    fn insert(&self, id: String, mut waiter: Waiter) {
        use crate::access::stricter;
        let mut all = self.all.locked();
        for other in all.values_mut().filter(|w| w.read_with == waiter.read_with) {
            // One without an answer after a week may be lost there: nothing asked from then on counts it.
            if other.asked_at + SESSION_WAIT_MS > waiter.asked_at {
                waiter.beside = stricter(waiter.beside, stricter(other.others, other.beside));
            }
            other.beside = stricter(other.beside, waiter.others);
        }
        all.insert(id, waiter);
    }

    fn take(&self, id: &str) -> Option<Waiter> {
        self.all.locked().remove(id)
    }

    /// Whether request `id` still waits for its answer.
    fn waits(&self, id: &str) -> bool {
        self.all.locked().contains_key(id)
    }

    fn took_back(&self, id: &str) {
        let mut taken_back = self.taken_back.locked();
        taken_back.push_back(id.to_owned());
        if taken_back.len() > ANSWERED_KEPT {
            taken_back.pop_front();
        }
    }

    fn was_taken_back(&self, id: &str) -> bool {
        self.taken_back.locked().iter().any(|t| t == id)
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
        if gone { Answer::Ended(false) } else { Answer::Ends(Box::new(waiter)) }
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
    Ends(Box<Waiter>),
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
    let mut timer = tokio::time::interval(Duration::from_hours(1));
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
        replied(hub, &id, waiter, why, Some(RequestStatus::Failed), hops, None);
    }
}

/// When a request to `to` stops waiting: never for a Codync bot.
fn wait_until(hub: &Hub, to: &Target) -> Option<i64> {
    (!offers_bot(hub, to)).then(|| crate::store::now_ms() + SESSION_WAIT_MS)
}

/// Where the outcome of a request from another computer goes.
#[derive(Clone)]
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
        let status = meta(m, "codync").and_then(|status| serde_json::from_value(status.clone()).ok());
        let heard = held_answer(m, waiter.beside);
        replied(hub, id, waiter, &m.body, status, m.hops, Some(heard));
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
            if m.reply_to.as_deref().is_some_and(|id| hub.waiting.was_taken_back(id)) {
                crate::analytics::network_failed(hub, NetworkStage::TakenBackAnswered);
            }
            note(hub, network, &target, m);
            Ok(())
        }
        Ok((target, access)) => requested(hub, network, &target, m, access, back),
        // The bot went away after this computer took the request, or it doesn't take the sender's
        // requests: the sender would wait for good.
        Err(error) if m.wake && m.reply_to.is_none() => {
            failed_back(hub, &back, format!("Couldn't take it: {error:#}"), m.hops);
            Err(error)
        }
        Err(error) => Err(error),
    }
}

fn meta<'a>(m: &'a Message, key: &str) -> Option<&'a Value> {
    m.meta.as_ref()?.get(key)
}

/// What holds an answer as it came in.
struct Heard {
    /// This computer's rules for whoever gave it.
    rule: Access,
    /// Its words, where they were said: the level they came at, and what they may repeat of what that agent heard from
    /// here ([`Waiter::beside`]), which is nothing new there.
    words: Hold,
}

/// What holds the answer in `m`. One that doesn't say how others' words in it are held (`meta.others`), from an agent that
/// is no Codync bot or a host before 2.65.0, may repeat what `beside` holds too.
fn held_answer(m: &Message, beside: Access) -> Heard {
    let beside = if meta(m, "others").is_some() { Access::Allow } else { beside };
    Heard { rule: m.access, words: Hold::message(m.level).joined(Hold::of_side(beside)) }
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
            failed_back(hub, back, format!("Couldn't take it: {error:#}"), m.hops);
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
// interface-text-ok: a name; a conversation shows its two parts (`peer`) in the app's words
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
    let origin = super::conversation::at(hub, turn).map(|c| c.id);
    let hops = super::reserve(hub, source, turn, None)?;
    // The level this turn is held to travels with the letter: the other computer holds its side session to the stricter
    // of it and its own rule for this bot (docs/features/conversations.md#sending-on-from-a-held-side-session).
    let level = hub.ceilings.carried(turn);
    // ponytail: the slot covers sending only; the other computer bounds the work it takes on.
    let letter = Letter::new(from, to.address.clone(), message).hops(hops).level(level);
    let asker = crate::chat::work::thread_reply::asking(hub, turn);
    let result = send(hub, &node, source, to, letter, Asking { turn, origin, asker }).await;
    hub.team.release_message(&source.id);
    result
}

async fn send(
    hub: &Arc<Hub>,
    node: &Node,
    source: &BotConfig,
    to: &Target,
    letter: Letter,
    asking: Asking<'_>,
) -> Result<Value> {
    let Asking { turn, origin, asker } = asking;
    // A thread waits only for a Codync bot, which always answers; an agent's session may never.
    let waits = asker.is_some() && offers_bot(hub, to);
    let (id, address, computer) = (letter.id.clone(), hub.network.address_text(to), letter.to.computer.clone());
    let peer = peer_name(hub, &to.network, &letter.to);
    expire(hub);
    let rule = computer_rule(&to.network, &letter.to, None);
    let (body, floor) = (&letter.body, letter.level);
    let from = origin.clone().or_else(|| asker.as_ref().map(|thread| thread.task_id.clone()));
    let until = wait_until(hub, to);
    let asked =
        Asked { source, id: &id, address: &address, peer: &peer, rule: &rule, body, floor, origin, asker, until };
    let entry = open_request(hub, asked, None, letter.hops)?;
    let letter = asked_in(hub, letter, &entry, from);
    // Before it goes out: an answer can come before the send returns.
    if waits {
        crate::chat::work::thread_reply::sent(hub, turn, &id);
    }
    let said = match node.send(letter).await {
        Ok(Sent::Delivered) => {
            super::conversation::started(hub, &entry);
            // interface-text-ok: the bot that asked reads it
            format!("Queued on {computer}.")
        }
        Ok(Sent::Queued) => {
            // Stopped while this computer tried to reach that one: it doesn't go later either.
            if !hub.waiting.waits(&id) {
                take_back(hub, &id);
            }
            // interface-text-ok: the bot that asked reads it
            format!("{computer} is away; it gets this when it's back (within a day).")
        }
        Err(error) => {
            crate::analytics::network_failed(hub, NetworkStage::Send);
            crate::chat::work::thread_reply::closed(hub, turn, &id);
            return Err(fail_request(hub, &id, &entry, error));
        }
    };
    Ok(json!({
        "requestId": id, "botId": address, "name": peer, "status": RequestStatus::Queued,
        // interface-text-ok: the bot that asked reads it
        "note": format!("{said} The reply comes back to you as a new turn where you asked: don't wait or poll for it."),
    }))
}

/// `letter` with where it was asked `from` (a conversation here, or a thread) and the level of what others had said there,
/// while either it or that holds anything: the computer it goes to has one conversation for all that this bot asks its
/// bot at that level, and says with an answer when that may repeat what another asked (`conversation::others_in_answer`).
/// `entry`: its message here.
fn asked_in(hub: &Hub, letter: Letter, entry: &str, from: Option<String>) -> Letter {
    let others = super::conversation::record(hub, entry).and_then(|request| request.others).unwrap_or(Access::Allow);
    let Some(from) = from.filter(|_| letter.level.is_ceiling() || others.is_ceiling()) else { return letter };
    let here = hub.store.entry(entry).is_some_and(|asked| asked.bot_id == from);
    letter.meta(json!({"askedIn": if here { HERE } else { &from }, "others": others}))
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
    /// How the recipient is shown, and who it is to the access rules.
    peer: &'a str,
    rule: &'a PeerRule,
    body: &'a str,
    /// The level the asking turn was held to, which opens the conversation at that floor (`Conversation::floor`).
    floor: Access,
    /// The conversation it asked from.
    origin: Option<String>,
    /// The thread that asked, where the answer goes (`work::thread_reply`).
    asker: Option<Asker>,
    /// When it stops waiting ([`Waiter::until`]).
    until: Option<i64>,
}

/// Opens `asked`: its message in the bot's conversation with that agent, and the waiter its answer ends. `session`:
/// the session here it goes to, and the address the letter is signed with. Returns the message's entry id.
fn open_request(hub: &Hub, asked: Asked<'_>, session: Option<(&Session, String)>, hops: u8) -> Result<String> {
    let Asked { source, id, address, peer, rule, body, floor, origin, asker, until } = asked;
    let other = Side::Peer { id: address, name: peer, rule };
    let conversation = super::conversation::between(hub, source, other, floor)?;
    let new = super::conversation::New {
        id,
        from: Side::Bot(source),
        to: other,
        text: body,
        hops,
        origin: origin.as_deref(),
        others: None,
        asker: asker.as_ref(),
    };
    let entry = super::conversation::open(hub, &conversation.id, &new)?;
    let others = super::conversation::record(hub, &entry).and_then(|request| request.others);
    let read_with = match &session {
        // It may go by a new address meanwhile.
        Some((to, _)) => to.key.clone(),
        None if until.is_some() => address.to_owned(),
        None => conversation.id,
    };
    let waiter = Waiter {
        to: ReplyTo::Bot { id: source.id.clone(), entry: entry.clone(), origin },
        quote: truncate(body, REQUEST_QUOTE_BYTES),
        peer: peer.to_owned(),
        hops: if session.is_some() { hops } else { 0 },
        session: session.map(|(to, signed)| (to.key.clone(), signed, to.kind)),
        until,
        read_with,
        asked_at: crate::store::now_ms(),
        others: others.unwrap_or(Access::Allow),
        beside: Access::Allow,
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
        } else {
            take_back(hub, &id);
        }
        let hops = waiter.hops;
        replied(hub, &id, waiter, "", Some(RequestStatus::Cancelled), hops, None);
    }
}

/// A request that was stopped, while its letter may still wait for a computer that is away: it never goes, so no work
/// starts there that nobody waits for.
fn take_back(hub: &Hub, id: &str) {
    if hub.network.take_back(id) {
        hub.waiting.took_back(id);
        crate::analytics::capture(hub, crate::analytics::Event::NetworkLetterTakenBack, serde_json::Map::new());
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
    // Its row says how its answer is read ([`replied`]).
    let rule = PeerRule::Sender { from: to.sender().word() };
    let (address, floor) = (&to.address, Access::Allow);
    // It may never answer: its request stops waiting after a while.
    let until = Some(crate::store::now_ms() + SESSION_WAIT_MS);
    let asked =
        Asked { source, id: &id, address, peer: address, rule: &rule, body: message, floor, origin, asker, until };
    let entry = open_request(hub, asked, session, hops).inspect_err(|_| failed())?;
    if let Err(error) = super::mailbox::post(hub, to, Mail::new(Some(&id), &from, message, None)) {
        failed();
        return Err(fail_request(hub, &id, &entry, error));
    }
    crate::analytics::network_session(hub, crate::analytics::SessionAction::Asked, to.kind);
    super::conversation::started(hub, &entry);
    Ok(json!({
        "requestId": id, "botId": to.address, "status": RequestStatus::Queued,
        // interface-text-ok: the bot that asked reads it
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
        Answer::Ends(waiter) => *waiter,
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
            anyhow::bail!("letter {reply_to} came from {handle}: answer it with to \"bot:{handle}\"");
        }
        Answer::Unknown => return Ok(false),
    };
    let (hops, beside) = (waiter.hops, waiter.beside);
    // Its letter carries no level: its answer is read at the row it has now, and at what else it was asked with it.
    let heard = Heard { rule: Access::Allow, words: Hold::of_side(beside) };
    replied(hub, reply_to, waiter, body, None, hops, Some(heard));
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
            replied(hub, id, waiter, why, Some(RequestStatus::Failed), hops, None);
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
    let waiter = Waiter {
        to: ReplyTo::Replies,
        quote,
        peer: peer.to_owned(),
        session: None,
        hops: 0,
        until,
        // It hears its answer in its own mailbox, which nothing said to a bot here holds.
        read_with: id.to_owned(),
        asked_at: crate::store::now_ms(),
        others: Access::Allow,
        beside: Access::Allow,
    };
    hub.waiting.insert(id.to_owned(), waiter);
}

/// Which cloud assistant a letter signed `cloud-assistant` is from (`meta.cloud.client`); none from an older computer.
fn cloud_client(m: &Message) -> Option<&str> {
    m.meta.as_ref().and_then(|meta| meta["cloud"]["client"].as_str())
}

/// A bot on another computer (or any agent there) asks one of this computer's bots, at `access`, carrying the level its
/// turn was held to (`m.level`).
fn requested(
    hub: &Arc<Hub>,
    network: &str,
    target: &BotConfig,
    m: &Message,
    access: Access,
    back: Return,
) -> Result<()> {
    // The user's brake on rounds, this bot's own: a chain from elsewhere reaching it stops here.
    if let Err(why) = super::limit::rounds(hub, target, m.hops) {
        failed_back(hub, &back, format!("Couldn't take it: {why}"), m.hops);
        return Ok(());
    }
    let peer = peer_name(hub, network, &m.from);
    let from = hub.network.address_text(&Target { network: network.to_owned(), address: m.from.clone() });
    let mut lifetime = MessageLifetime::new(hub, &m.id, &m.body, Back::Remote(back), &target.name, m.hops);
    let cloud = (m.from.agent == super::assistant::HANDLE).then(|| cloud_client(m).unwrap_or_default().to_owned());
    let rule = computer_rule(network, &m.from, cloud);
    let other = Side::Peer { id: &from, name: &peer, rule: &rule };
    // The level the sender's turn was held to is the conversation's floor: every turn of the side session here is
    // held to the stricter of it and the rule as it is now.
    let conversation = super::conversation::between(hub, target, other, m.level)?;
    let asked_in = meta(m, "askedIn").and_then(Value::as_str);
    let new = super::conversation::New {
        id: &m.id,
        from: other,
        to: Side::Bot(target),
        text: &m.body,
        hops: m.hops,
        origin: asked_in.map(|from| if from == HERE { conversation.id.as_str() } else { from }),
        others: meta(m, "others").map(super::conversation::level_of_others),
        asker: None,
    };
    lifetime.entry = Some(super::conversation::open(hub, &conversation.id, &new)?);
    let who = format!("{peer}, an agent on another of the user's computers,");
    // What the rules say now, which the bot's side session is held to at each of its turns.
    let access = crate::access::stricter(access, super::conversation::level(hub, &conversation, &target.id));
    let prompt = request_prompt(&who, &peer, &from, &m.id, access, &m.body);
    lifetime.deliver(&target.id, &conversation.id, prompt)
}

/// Who `address` on network `network` is to this computer's access rules, and the cloud assistant's client when it
/// wrote through that computer.
fn computer_rule(network: &str, address: &Address, cloud: Option<String>) -> PeerRule {
    PeerRule::Computer {
        network: network.to_owned(),
        computer: address.computer.clone(),
        agent: address.agent.clone(),
        cloud,
    }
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

/// The outcome of a request from another computer goes back to the agent that sent it. `others`: the level its answer
/// carries (`conversation::others_in_answer`), or why there is none, which then stays here: the letter that says so
/// carries no level.
pub(super) fn answer(
    hub: &Arc<Hub>,
    to: &Return,
    outcome: &std::result::Result<String, String>,
    others: Access,
    hops: u8,
) {
    match outcome {
        Ok(reply) => send_back(hub, to, reply.clone(), RequestStatus::Completed, others, hops),
        Err(_) if others.is_ceiling() => failed_back(hub, to, super::restart::WITHHELD_ELSEWHERE.to_owned(), hops),
        Err(detail) => failed_back(hub, to, format!("Couldn't finish: {detail}"), hops),
    }
}

pub(super) fn cancelled(hub: &Arc<Hub>, to: &Return, hops: u8) {
    send_back(hub, to, STOPPED.to_owned(), RequestStatus::Cancelled, Access::Allow, hops);
}

/// Why no answer comes goes back to the agent that asked: this host's word, which carries no level.
fn failed_back(hub: &Arc<Hub>, to: &Return, why: String, hops: u8) {
    send_back(hub, to, why, RequestStatus::Failed, Access::Allow, hops);
}

/// The letter back, whose words carry `level` ([`Letter::level`]). A computer whose Codync can't read one that does never
/// takes it, one that can't hold that agent to it refuses it, and nothing ends the request there: its agent hears why,
/// and none of the words.
fn send_back(hub: &Arc<Hub>, to: &Return, mut body: String, status: RequestStatus, level: Access, hops: u8) {
    let Ok(slot) = hub.network.slot(Some(&to.network)) else { return };
    let held = level.is_ceiling();
    if held && !slot.node.reads_levels(&to.to.computer) {
        return kept_back(hub, to, &too_old(&to.to.computer), hops);
    }
    if body.trim().is_empty() {
        body = "(no reply)".into();
    }
    let letter = Letter::new(to.from.clone(), to.to.clone(), truncate(&body, codync_network::MAX_BODY))
        .reply_to(to.request.clone())
        .hops(hops)
        .meta(json!({"codync": status, "others": level}))
        .level(level);
    let id = letter.id.clone();
    let (node, hub, to) = (slot.node, hub.clone(), to.clone());
    tokio::spawn(async move {
        let sent = node.send(letter).await;
        drop(node);
        match sent {
            Ok(Sent::Queued) if held => {
                let host = Arc::downgrade(&hub);
                drop(hub);
                follow(host, to, id, hops).await;
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't send a reply to another computer");
                match error.downcast_ref::<Refused>() {
                    Some(refused) if held => kept_back(&hub, &to, &refused.to_string(), hops),
                    _ => crate::analytics::network_failed(&hub, NetworkStage::Reply),
                }
            }
        }
    });
}

/// Answer `id`, which carries a level, waits for its asker's computer, away or still starting: that one may yet refuse
/// it, or turn out too old to read it, and then its agent hears why as at once. The host and its network aren't kept
/// going for it.
async fn follow(hub: Weak<Hub>, to: Return, id: String, hops: u8) {
    let computer = &to.to.computer;
    let since = Instant::now();
    while since.elapsed() < codync_network::LETTER_WAITS {
        tokio::time::sleep(FOLLOWED_EVERY).await;
        let Some(hub) = hub.upgrade() else { return };
        let Ok(slot) = hub.network.slot(Some(&to.network)) else { return };
        let why = match slot.node.went(&id) {
            Some(Went::Refused(reason)) => Refused { computer: computer.clone(), reason }.to_string(),
            Some(Went::Taken | Went::Expired) => return,
            // Taken back here, unless it went just now.
            None if !slot.node.reads_levels(computer) && slot.node.forget(&id) => too_old(computer),
            None => continue,
        };
        return kept_back(&hub, &to, &why, hops);
    }
}

/// Why an answer that carries a level doesn't go to `computer` ([`Node::reads_levels`]).
fn too_old(computer: &str) -> String {
    format!(
        "it holds words the user's access rules keep at a lower level, and the Codync on {computer} is too old to take \
         those. Once Codync is updated on {computer}, ask again."
    )
}

/// An answer didn't go at the level its words carry, as `why` says: its asker hears that much, which carries none.
fn kept_back(hub: &Arc<Hub>, to: &Return, why: &str, hops: u8) {
    crate::analytics::network_failed(hub, NetworkStage::LevelUnread);
    failed_back(hub, to, format!("Couldn't pass the answer on: {why}"), hops);
}

/// The outcome of a request this computer's bot sent: it ends and the sender gets a reply turn where it asked, also
/// when the other side's user stopped the work. `heard`: what held the other side's answer as it came in, which is read
/// no looser than the rules say now; none for this host's own word that no answer comes, which nothing holds.
fn replied(
    hub: &Hub,
    id: &str,
    waiter: Waiter,
    body: &str,
    status: Option<RequestStatus>,
    hops: u8,
    heard: Option<Heard>,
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
    // Read at the sender's side of the conversation, as the rules say now: another computer's rule, a session's row or a
    // cloud assistant's.
    let hold = heard.as_ref().map_or(Hold::FREE, |heard| {
        let words = super::conversation::held_as_read(hub, &entry, heard.words);
        Hold::of_side(heard.rule).joined(words).joined(super::answered_at(hub, &entry, &sender))
    });
    let outcome = match status {
        Some(RequestStatus::Cancelled) => {
            let detail = format!("{peer} was stopped before finishing. Partial work may have happened.");
            super::conversation::finish(hub, &entry, &End::Cancelled(&detail), true);
            Err(detail)
        }
        Some(RequestStatus::Failed) => {
            super::conversation::finish(hub, &entry, &End::Failed(body), true);
            Err(body.to_owned())
        }
        // A reply, also from an agent that isn't a Codync bot (it sends no `meta`).
        _ => {
            let text = truncate(body, MAX_MESSAGE_BYTES);
            let held = heard.map_or(Hold::FREE, |heard| heard.words);
            super::conversation::finish(hub, &entry, &End::Replied { text: &text, shown: false, held }, true);
            Ok(text)
        }
    };
    let reply = BotReply {
        request_id: id.to_owned(),
        quote: waiter.quote,
        from_name: peer.clone(),
        outcome,
        hops,
        hold,
        entry: Some(entry.clone()),
        elsewhere: true,
        via: super::Via::ToBot,
    };
    let asker = super::conversation::asker(hub, &entry);
    super::send_reply(hub, &sender, origin.as_deref(), asker.as_ref(), reply);
}

#[cfg(test)]
mod waiting_tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    #[tokio::test]
    async fn stop_in_a_conversation_ends_the_request_that_left_this_computer() {
        let hub = hub();
        let source = bot("a", "Ada", "/tmp");
        hub.store.save_bot(&source).expect("saved");
        let rule = computer_rule("n", &"rev@laptop".parse().expect("an address"), None);
        let asked = Asked {
            source: &source,
            id: "r1",
            address: "rev@laptop",
            peer: "Rev",
            rule: &rule,
            body: "look",
            floor: Access::Allow,
            origin: None,
            asker: None,
            until: None,
        };
        let entry = open_request(&hub, asked, None, 0).expect("asked");
        let conversation = hub.store.entry(&entry).expect("there").bot_id;
        super::super::conversation::cancel(&hub, &conversation);
        assert!(hub.waiting.take("r1").is_none(), "a late answer finds nothing to end");
        let request = hub.store.entry(&entry).expect("there").data;
        assert_eq!(request["request"]["status"], "cancelled");
    }

    fn waiter(until: Option<i64>) -> Waiter {
        Waiter {
            to: ReplyTo::Replies,
            quote: String::new(),
            peer: "x".into(),
            session: None,
            hops: 0,
            until,
            read_with: "x".into(),
            asked_at: 0,
            others: Access::Allow,
            beside: Access::Allow,
        }
    }

    /// An agent reads together what it is asked from here, so an answer may repeat what others had told whoever else asked,
    /// for as long as that one waits. One that never gets an answer counts for a week.
    #[test]
    fn an_answer_may_repeat_what_others_told_whoever_else_waits_for_that_agent() {
        let waiting = Waiting::default();
        let asks = |id: &str, read_with: &str, asked_at: i64, others: Access| {
            waiting.insert(id.into(), Waiter { read_with: read_with.into(), asked_at, others, ..waiter(None) });
        };
        let beside = |id: &str| waiting.all.locked()[id].beside;
        asks("lead", "codex", 0, Access::Allow);
        asks("scout", "codex", 1, Access::Ask);
        asks("editor", "codex", 2, Access::Allow);
        asks("other", "claude", 2, Access::Allow);
        let expected = [Access::Ask, Access::Allow, Access::Ask, Access::Allow];
        assert_eq!(["lead", "scout", "editor", "other"].map(beside), expected, "before and after, and its own not");
        waiting.take("scout").expect("answered");
        asks("critic", "codex", 3, Access::Auto);
        assert_eq!(
            [beside("critic"), beside("lead")],
            [Access::Ask; 2],
            "read by the same session since the scout asked"
        );
        for id in ["lead", "editor", "critic"] {
            waiting.take(id).expect("answered");
        }
        asks("scout", "codex", 4, Access::Ask);
        asks("within", "codex", SESSION_WAIT_MS + 3, Access::Allow);
        assert_eq!(beside("within"), Access::Ask);
        waiting.take("within").expect("answered");
        asks("after", "codex", SESSION_WAIT_MS + 4, Access::Auto);
        assert_eq!(beside("after"), Access::Allow, "the scout's is lost there");
        assert_eq!(beside("scout"), Access::Auto, "and if it isn't, its answer may repeat what came since");
    }

    /// A Codync bot's answer says how others' words in it are held; any other may repeat what else its agent was asked.
    #[test]
    fn an_answer_that_says_how_others_words_are_held_counts_nothing_beside() {
        let answer = |meta: Option<Value>, level: Access| Message {
            id: "a".into(),
            from: "rev@laptop".parse().expect("an address"),
            to: "ada".into(),
            body: "done".into(),
            wake: true,
            reply_to: Some("r".into()),
            hops: 0,
            meta,
            access: Access::Auto,
            level,
        };
        let words = |meta: Option<Value>, level: Access| held_answer(&answer(meta, level), Access::Ask).words;
        let older = json!({"codync": "completed"});
        assert_eq!([words(None, Access::Allow), words(Some(older), Access::Allow)], [Hold::of_side(Access::Ask); 2]);
        for level in [Access::Allow, Access::Auto] {
            let says = json!({"codync": "completed", "others": level});
            assert_eq!(words(Some(says), level), Hold::message(level));
        }
        assert_eq!(held_answer(&answer(None, Access::Allow), Access::Allow).rule, Access::Auto);
    }

    #[test]
    fn only_a_wait_that_is_over_is_taken() {
        let waiting = Waiting::default();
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
            session: Some(("codex:t".into(), "b".into(), AgentKind::Codex)),
            ..waiter(None)
        };
        waiting.insert("gone".into(), to_bot);
        assert!(matches!(waiting.answer("gone", "codex:t", "b", "b", |_| false), Answer::Ended(false)));
        assert_eq!(ended("codex:t", "gone"), Some(false));
    }
}
