//! Bot messages to and from the user's other computers, over codync-network. A question to a bot elsewhere is a letter to
//! its address (`reviewer@desk`); what comes of it is a letter back that names it in `reply_to`, with `meta.codync`
//! saying how it ended. Agents that aren't Codync bots (a Claude Code session, a terminal) use the same letters, and a
//! bot's question to a session on this computer waits for that session's answer the same way.
//!
//! The questions are kept with every other one (`store::rounds::Question::letter`), so an answer finds its own whenever
//! it comes, also at the next host ([`left`]). Only a letter that waits for a computer that is away is this host's alone
//! (its network's outbox): how it went is looked at now and then ([`look`]), and the next host sends it again.

use super::conversation;
use super::{MAX_MESSAGE_BYTES, RequestStatus, Side, visible_bot};
use crate::LockExt;
use crate::access::stricter;
use crate::analytics::{NetworkStage, SessionAction};
use crate::chat::group::across;
use crate::chat::rounds::{self, Ask, End};
use crate::chat::work::asks;
use crate::chat::work::names;
use crate::hub::Hub;
use crate::network::sessions::{Mail, Session};
use crate::network::{Recipient, Slot, Target};
use crate::store::rounds::{Back, ForHome, Lead, Letter as Carrier, Levels, Question, Reason, State, ToSession, Via};
use crate::store::{BotConfig, EntryKind, Lane, PeerRule, now_ms};
use anyhow::{Result, anyhow, bail};
use codync_agent::acp::truncate;
use codync_network::{Access, AgentKind};
use codync_network::{Address, Letter, Message, Node, Refused, Sent, Went};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// The letters this host has under way beside what the store keeps of them.
#[derive(Default)]
pub struct Waiting {
    /// Those a mailbox here (a cloud assistant's, a session's) sent to other computers, by id, until their outcome
    /// comes back, each with when it stops waiting (Unix ms).
    mailboxes: Mutex<HashMap<String, i64>>,
    /// Those that wait for a computer that is away, by id: the network they go through, and what they bring.
    away: Mutex<HashMap<String, (String, Brings)>>,
}

/// What a letter brings a computer that is away.
enum Brings {
    /// The question of the letter's id, which a bot or thread here asked.
    Question,
    /// What came of this question, which an agent there asked.
    Answer(String),
}

/// How long a letter waits for its answer: a session may never read it, and a computer may never come back.
const ANSWER_WAIT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// How long a letter waits for a computer that is away, as its network's outbox keeps it, and how long one that arrived
/// keeps whoever asked waiting on a turn there.
const AWAY_MS: i64 = 24 * 60 * 60 * 1000;

/// How a question's letter names the page of its own two sides as where it was asked from (`meta.askedIn`).
const HERE: &str = "here";
/// How often an answer that carries a level and waits for its asker's computer is looked after ([`follow`]).
const FOLLOWED_EVERY: Duration = Duration::from_secs(5);

const NO_ANSWER: &str = "No answer within a week: it never read or answered this.";
const STAYED_AWAY: &str = "That computer didn't come back within a day, so it never got this.";

impl Waiting {
    /// Whether request `id` was a mailbox's that waited: it waits no more.
    fn take(&self, id: &str) -> bool {
        self.mailboxes.locked().remove(id).is_some()
    }

    /// The mailboxes' requests whose wait is over, taken.
    fn expired(&self, now: i64) -> Vec<String> {
        let mut all = self.mailboxes.locked();
        all.extract_if(|_, until| *until <= now).map(|(id, _)| id).collect()
    }
}

/// Ends requests whose wait ran out, every hour, so one that is never answered doesn't wait on in the asker's chat until
/// the next request comes.
pub(crate) async fn expire_loop(hub: Arc<Hub>) {
    let mut timer = tokio::time::interval(Duration::from_hours(1));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        expire(&hub);
    }
}

/// Ends the requests that waited their full time for an answer, as failed.
fn expire(hub: &Hub) {
    let now = now_ms();
    for id in hub.waiting.expired(now) {
        super::assistant::answered(hub, &id, Err(NO_ANSWER.to_owned()));
    }
    for question in rounds::open_questions(hub).iter().filter(|q| q.waits()) {
        let Some(carrier) = question.letter.as_ref().filter(|carrier| carrier.until <= now) else { continue };
        if rounds::end(hub, &question.id, &End::failed(Reason::Expired, NO_ANSWER))
            && let Some(session) = &carrier.session
        {
            crate::analytics::network_session(hub, SessionAction::Expired, session.kind);
        }
    }
}

/// How the letters went that waited for a computer that was away, an end to what no computer took within a day, and
/// who waits on a turn at one that took theirs longer ago than that.
pub(in crate::chat) fn look(hub: &Hub) {
    for slot in hub.network.slots() {
        if slot.node.take_deferred_answer() {
            crate::analytics::network_failed(hub, NetworkStage::ReplyDeferred);
        }
    }
    let waiting: Vec<(String, String)> =
        hub.waiting.away.locked().iter().map(|(id, (network, _))| (id.clone(), network.clone())).collect();
    for (id, network) in waiting {
        let went = match hub.network.slot(Some(&network)) {
            Ok(slot) => slot.node.went(&id),
            // This computer left it, and its letters went with it.
            Err(error) => Some(Went::Refused(format!("{error:#}"))),
        };
        let Some(went) = went else { continue };
        let Some((_, brings)) = hub.waiting.away.locked().remove(&id) else { continue };
        match (brings, went) {
            (Brings::Question, Went::Taken) => drop(rounds::took(hub, &id, false)),
            (Brings::Question, Went::Refused(why)) => {
                crate::analytics::network_failed(hub, NetworkStage::Send);
                rounds::end(hub, &id, &End::failed(Reason::Refused, why));
            }
            (Brings::Question, Went::Expired) => {
                rounds::end(hub, &id, &End::failed(Reason::Expired, STAYED_AWAY));
            }
            (Brings::Answer(question), outcome) => {
                if let Went::Refused(reason) = outcome {
                    report_reply_refusal(hub, &reason);
                }
                rounds::heard(hub, &question);
            }
        }
    }
    let old = now_ms() - AWAY_MS;
    for question in rounds::open_questions(hub) {
        if !question.waits() {
            if matches!(question.back, Back::Computer { .. }) && question.ended_at.is_some_and(|at| at <= old) {
                rounds::heard(hub, &question.id);
            }
            across::ended(hub, &question, now_ms());
        } else if leaves(&question) && question.asked_at <= old {
            if question.begun {
                rounds::takes_long(hub, &question);
            } else {
                rounds::end(hub, &question.id, &End::failed(Reason::Expired, STAYED_AWAY));
            }
        }
    }
}

/// Whether a letter takes `question` to another computer.
fn leaves(question: &Question) -> bool {
    question.letter.as_ref().is_some_and(|carrier| carrier.session.is_none())
}

/// Where the outcome of a request from another computer goes.
#[derive(Clone)]
struct Return {
    /// The network the request came through (`network::Slot::id`).
    network: String,
    to: Address,
    request: String,
    /// The answering bot's address name when the request came.
    from: String,
    /// What that computer calls the place it was asked from (`meta.askedIn`): it only tells its questions apart.
    asked_in: Option<String>,
}

impl Return {
    /// As the question keeps it.
    fn kept(&self) -> Back {
        Back::Computer {
            network: self.network.clone(),
            address: self.to.to_string(),
            letter: self.request.clone(),
            signed: self.from.clone(),
            asked_in: self.asked_in.clone(),
        }
    }

    fn of(back: &Back) -> Option<Self> {
        let Back::Computer { network, address, letter, signed, asked_in } = back else { return None };
        Some(Self {
            network: network.clone(),
            to: address.parse().ok()?,
            request: letter.clone(),
            from: signed.clone(),
            asked_in: asked_in.clone(),
        })
    }
}

/// What is left to send on the network `slot` as it comes up here: the answers to the last host's letters still come past
/// the rules there, and what no computer was handed (questions never taken, answers never got or given before now) is
/// returned, to go ([`listen`]). Nothing this host sent itself is among it: it is read in the step that brings the network
/// up.
pub(crate) fn left(hub: &Hub, slot: &Slot) -> Vec<Question> {
    let mut again = Vec::new();
    for question in rounds::open_questions(hub) {
        if question.waits() {
            let there = target_of(hub, &question).filter(|to| to.network == slot.id);
            let Some((to, letter)) = there.zip(question.letter.as_ref()) else { continue };
            slot.node.still_asks(&question.id, &letter.signed, &to.address.computer);
            if !question.begun {
                again.push(question);
            }
        } else if Return::of(&question.back).is_some_and(|back| back.network == slot.id) {
            again.push(question);
        }
    }
    again
}

/// The agent elsewhere that a letter takes `question` to, as its page keeps it.
fn target_of(hub: &Hub, question: &Question) -> Option<Target> {
    if !leaves(question) {
        return None;
    }
    target(&conversation::get(&hub.store, &question.page)?.conversation?.peer?.rule?)
}

/// Where the agent on another computer that `rule` names is reached.
pub(super) fn target(rule: &PeerRule) -> Option<Target> {
    let PeerRule::Computer { network, computer, agent, .. } = rule else { return None };
    Some(Target { network: network.clone(), address: Address { agent: agent.clone(), computer: computer.clone() } })
}

/// Sends what the last host left ([`left`]): an answer, and a question as the same letter (its id, and the name it was
/// signed with), so a computer that has it already takes it once.
fn send_again(hub: &Arc<Hub>, question: &Question) {
    if !question.waits() {
        return answered(hub, question);
    }
    let letter = target_of(hub, question).and_then(|to| {
        let node = hub.network.slot(Some(&to.network)).ok()?.node;
        let from = question.letter.as_ref()?.signed.clone();
        if hub.network.bot_for(&from).is_none() {
            // Its bot goes by another name now.
            hub.network.send_as(&from).ok()?;
        }
        let asked = hub.store.entry(&question.entry)?;
        let letter = Letter::new(from, to.address, asked.data["text"].as_str()?);
        let letter = Letter { id: question.id.clone(), ..letter }.hops(question.hops);
        Some((to.network, node, carries(letter, question)))
    });
    let Some((network, node, letter)) = letter else {
        rounds::end(hub, &question.id, &End::failed(Reason::Gone, "The bot that asked can't write there any more."));
        return;
    };
    let hub = hub.clone();
    tokio::spawn(async move {
        let id = letter.id.clone();
        if let Err(error) = hand_over(&hub, &network, &node, letter).await {
            rounds::end(&hub, &id, &End::failed(Reason::Refused, format!("{error:#}")));
        }
    });
}

/// `letter`, which takes `question`, at the level of the turn that asked. Where that holds anything, it says where the
/// question was asked from too: the computer it goes to has one page for all that this bot asks its bot, and tells with
/// each answer what others than whoever asked had said there (`Question::held`).
fn carries(letter: Letter, question: &Question) -> Letter {
    let level = question.letter.as_ref().map_or(Access::Ask, |carrier| carrier.level);
    let letter = letter.level(level);
    if !level.is_ceiling() {
        return letter;
    }
    let place = question.place();
    let name = if place == question.page { HERE } else { &place };
    // Its round beside it: the next one there doesn't have what this one held. A 2.65.0 host reads the name alone.
    let round = question.from.as_ref().filter(|from| from.page == place).map(|from| from.round);
    letter.meta(json!({"askedIn": name, "askedRound": round}))
}

/// Hands `letter`, which carries the question of its id, to its computer, or leaves it waiting for one that is away.
async fn hand_over(hub: &Hub, network: &str, node: &Node, letter: Letter) -> Result<Sent> {
    let id = letter.id.clone();
    let sent = node.send(letter).await;
    let sent = sent.inspect_err(|_| crate::analytics::network_failed(hub, NetworkStage::Send))?;
    let away = sent == Sent::Queued;
    if away {
        hub.waiting.away.locked().insert(id.clone(), (network.to_owned(), Brings::Question));
    }
    // Stopped while this computer tried to reach that one: it doesn't go later either.
    if !rounds::took(hub, &id, away) {
        take_back(hub, &id);
    }
    Ok(sent)
}

/// The letters that reach this computer's bots.
/// `left`: what the last host left for its computers.
pub async fn listen(hub: Arc<Hub>, network: String, left: Vec<Question>, mut inbox: mpsc::Receiver<Message>) {
    for question in &left {
        send_again(&hub, question);
    }
    while let Some(m) = inbox.recv().await {
        if let Err(error) = take(&hub, &network, &m) {
            tracing::warn!(error = format!("{error:#}"), "couldn't take a letter from another computer");
            crate::analytics::network_failed(&hub, NetworkStage::Receive);
        }
    }
}

fn take(hub: &Arc<Hub>, network: &str, m: &Message) -> Result<()> {
    if let Some(id) = m.reply_to.as_deref()
        && replied(hub, network, id, m)?
    {
        return Ok(());
    }
    let back = Return {
        network: network.to_owned(),
        to: m.from.clone(),
        request: m.id.clone(),
        from: m.to.clone(),
        asked_in: asked_in(m),
    };
    if let Some(session) = hub.network.sessions.by_address(&hub.store, &m.to) {
        return to_session(hub, &session, m, &back);
    }
    let target = hub.network.bot_for(&m.to).ok_or_else(|| anyhow!("no bot called {} here", m.to));
    let target = target.and_then(|bot| visible_bot(hub, &bot)).and_then(|bot| {
        // A cloud assistant asking through another computer: this one's rows for it decide too, as they do at each of
        // the bot's turns (`conversation::level`).
        if m.from.agent == super::assistant::HANDLE && m.reply_to.is_none() {
            super::assistant::letter_access(hub, cloud_client(m), &[&m.to], Some(&bot))?;
        }
        Ok(bot)
    });
    let request = m.wake && m.reply_to.is_none();
    let taken = match target {
        // A note, or an answer to a question given up meanwhile: the chat shows it.
        Ok(target) if !request => {
            note(hub, network, &target, m);
            Ok(())
        }
        Ok(target) => requested(hub, network, &target, m, &back),
        Err(error) => Err(error),
    };
    // The bot went away after this computer took the request, or it doesn't take the sender's requests: the sender
    // would wait for good.
    taken.inspect_err(|error| {
        if request {
            failed_back(hub, &back, format!("Couldn't take it: {error:#}"), m.hops, None);
        }
    })
}

/// Whether letter `m` was what came of request `id`, one of this computer's: a mailbox's, or a bot's or thread's
/// question, which it ends. One that came of a question given up meanwhile isn't.
fn replied(hub: &Hub, network: &str, id: &str, m: &Message) -> Result<bool> {
    let status: Option<RequestStatus> =
        m.meta.as_ref().and_then(|meta| serde_json::from_value(meta["codync"].clone()).ok());
    if hub.waiting.take(id) {
        match status {
            Some(RequestStatus::Cancelled) => super::assistant::cancelled(hub, id),
            Some(RequestStatus::Failed) => super::assistant::answered(hub, id, Err(m.body.clone())),
            _ => super::assistant::answered(hub, id, Ok(truncate(&m.body, MAX_MESSAGE_BYTES))),
        }
        return Ok(true);
    }
    let Some(question) = hub.store.question(id)?.filter(leaves) else { return Ok(false) };
    // Whoever hears it is held by what the rules let the agent that was asked do (`team::heard`). Another one's words are
    // held by its own rules beside that.
    let asked = target_of(hub, &question).is_some_and(|to| to.network == network && to.address == m.from);
    let held = Levels::of_others(if asked { m.level } else { stricter(m.level, m.access) });
    let end = match status {
        Some(RequestStatus::Cancelled) => {
            let why = format!("{} was stopped before finishing. Partial work may have happened.", question.name);
            End::failed(Reason::Stopped, why)
        }
        Some(RequestStatus::Failed) => End::Failed { why: m.body.clone(), reason: Reason::Error, held },
        // An answer, also from an agent that isn't a Codync bot (it sends no `meta`), at the level others' words in it
        // have there. For one that names none nothing is guessed: what a bot writes to such an agent by itself brings
        // others' held words only to who can be held to them (`conversation::carried_to`). What the rules let that
        // computer do holds whoever reads it, as they are then (`team::heard`).
        _ => End::Answered { text: truncate(&m.body, MAX_MESSAGE_BYTES), held, shown: false },
    };
    if rounds::end_after(hub, id, &end, m.hops) {
        return Ok(true);
    }
    // Taken back before it went, and yet it did.
    if question.reason == Some(Reason::Stopped) && !question.begun {
        crate::analytics::network_failed(hub, NetworkStage::TakenBackAnswered);
    }
    // What it has already, sent again by a host that couldn't tell.
    Ok(match &end {
        End::Failed { why, .. } if question.detail.as_ref() == Some(why) => true,
        _ => matches!(question.state, State::Answered | State::Passed),
    })
}

fn meta<'a>(m: &'a Message, key: &str) -> Option<&'a Value> {
    m.meta.as_ref()?.get(key)
}

/// What the computer letter `m` is from calls the place its question was asked in, by its round where it has any
/// ([`carries`]).
fn asked_in(m: &Message) -> Option<String> {
    let place = meta(m, "askedIn")?.as_str()?;
    let round = meta(m, "askedRound").and_then(Value::as_i64);
    Some(round.map_or_else(|| place.to_owned(), |round| format!("{place} {round}")))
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
            failed_back(hub, back, format!("Couldn't take it: {error:#}"), m.hops, None);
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

/// What a turn of one of this computer's bots asks an agent that isn't one of them.
struct Asked<'a> {
    id: &'a str,
    /// Its address, how it is shown, and who it is to the access rules.
    to: Side<'a>,
    text: &'a str,
    hops: u8,
    /// What it carries of the words the asking turn handled, which holds the round it joins; its letter says how far.
    levels: Levels,
    /// The name its letter is signed with, and the session here it goes to.
    signed: &'a str,
    session: Option<ToSession>,
    /// It is a Codync bot, whose host sees to it that an answer comes: a thread that asks waits for it.
    a_bot: bool,
}

/// Asks it on `source`'s page with that agent, for `turn`'s running turn. Before the letter goes: an answer can come
/// before the send returns.
fn open(hub: &Hub, source: &BotConfig, turn: &str, asked: Asked<'_>) -> Result<Question> {
    let Asked { id, to, text, hops, levels, signed, session, a_bot } = asked;
    let page = conversation::between(hub, source, to)?;
    let thread = asks::asking(hub, turn);
    // An answer that comes from any other agent still goes to the thread.
    let waits = thread.as_ref().is_some_and(|thread| thread.id == turn) && a_bot;
    let (until, level) = (now_ms() + ANSWER_WAIT_MS, levels.strictest());
    let letter = Carrier { signed: signed.to_owned(), session, until, level };
    let (place, serves) = super::asked_from(hub, turn);
    let ask = Ask {
        id,
        page: &page.id,
        from: Side::Bot(source),
        to,
        name: to.name(),
        text,
        via: Via::ToBot,
        lead: None,
        back: Back::to(thread.as_ref().unwrap_or(source)),
        signed: thread.as_ref().and_then(|thread| names::signed(&hub.store, thread)),
        place: place.as_deref(),
        serves,
        hops,
        levels,
        waiter: waits.then(|| turn.to_owned()),
        letter: Some(letter),
        cap: None,
    };
    super::asked(hub, source, &ask)
}

/// What a fork that asks on for its chat hears beside where its message went: no answer may ever come.
// interface-text-ok: the agent reads it
const CHAT_WAITS: &str = " Your own chat hears nothing of this talk before that answer: if it should know something \
    now, hand it on with report_conclusion.";

/// [`CHAT_WAITS`], where it is so for `question`.
fn chat_waits(question: &Question) -> &'static str {
    if question.for_home == ForHome::AskedOn { CHAT_WAITS } else { "" }
}

/// `bot_message_held`: a turn held by somebody's words wrote `to` an agent that nothing can hold to a level, which
/// `outcome` says how it went.
fn count_held(hub: &Hub, source: &BotConfig, to: &str, outcome: &str) {
    let properties = json!({"to": to, "outcome": outcome, "agent": source.backend});
    let properties = properties.as_object().cloned().unwrap_or_default();
    crate::analytics::capture(hub, crate::analytics::Event::BotMessageHeld, properties);
}

/// How far into its chain a message from `turn`'s running turn, on `source` or a thread of its, to an agent that is no
/// bot is. That one has no brake on rounds, and its answer comes back to `source`: this bot's counts
/// ([`super::limit::rounds`]).
fn hops_to_agent(hub: &Hub, source: &BotConfig, turn: &str) -> Result<u8> {
    let hops = super::hops(hub, source, turn, None)?;
    super::limit::rounds(hub, source, hops).map_err(|why| anyhow!(why))?;
    Ok(hops)
}

/// One of this computer's bots asks an agent on another computer.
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
    let rule = computer_rule(&to.network, &to.address, None);
    let a_bot = offers_bot(hub, to);
    // The level this turn is held to travels with the letter: the other computer holds its fork to the stricter of it
    // and its own rule for this bot (docs/features/conversations.md#sending-on-from-a-held-side-session). An agent there
    // that is no bot can't be held, so that computer refuses it what carries one: anybody's held words but its own.
    let (hops, levels) = if a_bot {
        (super::hops(hub, source, turn, None)?, conversation::carries(hub, turn))
    } else {
        (hops_to_agent(hub, source, turn)?, Levels::of_others(conversation::carried_to(hub, turn, &rule)))
    };
    let level = levels.strictest();
    let letter = Letter::new(from.clone(), to.address.clone(), message).hops(hops);
    let (id, address, computer) = (letter.id.clone(), hub.network.address_text(to), letter.to.computer.clone());
    let peer = peer_name(hub, &to.network, &letter.to);
    expire(hub);
    let to_peer = Side::Peer { id: &address, name: &peer, rule: &rule };
    let asked = Asked { id: &id, to: to_peer, text: message, hops, levels, signed: &from, session: None, a_bot };
    let question = open(hub, source, turn, asked)?;
    let held = hub.ceilings.carried(turn);
    // interface-text-ok: the bot that asked reads it
    let said = match hand_over(hub, &to.network, &node, carries(letter, &question)).await {
        Ok(Sent::Delivered) => format!("Queued on {computer}."),
        Ok(Sent::Queued) => waits_here(&computer, node.puts_off(&computer)),
        Err(error) => {
            if !a_bot && level.is_ceiling() && error.is::<Refused>() {
                count_held(hub, source, "elsewhere", "refused");
            }
            rounds::refused(hub, &id, &error);
            return Err(error);
        }
    };
    if held != level {
        count_held(hub, source, "elsewhere", "asked_back");
    }
    let waits = if a_bot { "" } else { chat_waits(&question) };
    Ok(json!({
        "requestId": id, "botId": address, "name": peer, "state": State::Waiting,
        // interface-text-ok: the bot that asked reads it
        "note": format!(
            "{said} The reply comes back to you by itself: don't wait or poll for it.{waits}"
        ),
    }))
}

/// Why a letter waits on this computer: `computer` is away, or answers and puts it off for the reason it gave.
// interface-text-ok: the bot that asked reads it
fn waits_here(computer: &str, put_off: Option<String>) -> String {
    match put_off {
        Some(why) => format!("{computer} puts it off: {why}. It waits here and goes by itself (within a day)."),
        None => format!("{computer} is away; it gets this when it's back (within a day)."),
    }
}

/// A question whose letter may still wait for a computer that is away was stopped: it never goes, so no work starts
/// there that nobody waits for.
pub(in crate::chat) fn stopped(hub: &Hub, question: &Question) {
    if leaves(question) {
        take_back(hub, &question.id);
    }
}

fn take_back(hub: &Hub, id: &str) {
    hub.waiting.away.locked().remove(id);
    if hub.network.take_back(id) {
        crate::analytics::capture(hub, crate::analytics::Event::NetworkLetterTakenBack, serde_json::Map::new());
    }
}

/// One of this computer's bots asks a coding agent's session here, or a cloud assistant in its mailbox here: the letter
/// waits there, and the answer (`replyTo` = the request's id) comes back as the bot's reply turn. Nothing can hold either
/// to a level, so none of anybody's held words but its own go to it.
pub(super) fn to_mailbox(hub: &Arc<Hub>, source: &BotConfig, turn: &str, to: &Session, message: &str) -> Result<Value> {
    super::check_message(message)?;
    // Its row says how its answer is read.
    let rule = PeerRule::Sender { from: to.sender().word() };
    let kind = if to.kind == AgentKind::Cloud { "cloud" } else { "session" };
    let held = hub.ceilings.carried(turn).is_ceiling();
    if conversation::carried_to(hub, turn, &rule).is_ceiling() {
        count_held(hub, source, kind, "refused");
        bail!(
            "the user's access rules hold this turn to a lower level because of words that aren't {to}'s own, and {to} \
             can't be held to it: nothing was sent",
            to = super::cloud_mail::shown(to)
        );
    }
    // Checked like any request (turn, usage brake).
    let hops = hops_to_agent(hub, source, turn)?;
    let id = uuid::Uuid::new_v4().to_string();
    // Signed with the bot's id, which no rename or restart changes, so an answer always finds it.
    let from = source.id.clone();
    let session = Some(ToSession { key: to.key.clone(), kind: to.kind });
    let peer = Side::Peer { id: &to.address, name: &to.address, rule: &rule };
    // Either failure is the store refusing a write: one category, `ask_failed`.
    let failed = || crate::analytics::network_session(hub, SessionAction::AskFailed, to.kind);
    let levels = Levels::default();
    let asked = Asked { id: &id, to: peer, text: message, hops, levels, signed: &from, session, a_bot: false };
    let question = open(hub, source, turn, asked).inspect_err(|_| failed())?;
    if let Err(error) = super::mailbox::post(hub, to, Mail::new(Some(&id), &from, message, None)) {
        failed();
        rounds::refused(hub, &id, &error);
        return Err(error);
    }
    crate::analytics::network_session(hub, SessionAction::Asked, to.kind);
    if held {
        count_held(hub, source, kind, "asked_back");
    }
    rounds::took(hub, &id, false);
    let waits = chat_waits(&question);
    // interface-text-ok: the bot that asked reads it
    let note = if to.kind == AgentKind::Cloud {
        let goes = super::cloud_mail::note(to);
        format!(
            "{goes} If it answers, the reply comes back to you by itself: don't wait or poll for \
             it.{waits}"
        )
    } else {
        format!(
            "Left in that coding agent's inbox: it reads its mail itself, so an answer may take a while or not come. If \
             it answers, the reply comes back to you by itself: don't wait or poll for it.{waits}"
        )
    };
    let to = super::cloud_mail::shown(to);
    Ok(json!({"requestId": id, "botId": to, "state": State::Waiting, "note": note}))
}

/// A session here answers `reply_to`: when that is a bot's request to it, the bot gets the answer
/// as its reply turn. False when it isn't one.
pub(super) fn session_replied(hub: &Hub, session: &Session, reply_to: &str, to: &str, body: &str) -> Result<bool> {
    let Some(question) = hub.store.question(reply_to)? else { return Ok(false) };
    let Some(letter) = &question.letter else { return Ok(false) };
    let Some(sent) = &letter.session else { return Ok(false) };
    if sent.key != session.key {
        bail!("letter {reply_to} went to another session: only that session can answer it");
    }
    // By the bot's id, its address now, or the one its letter was signed with; another bot's is a mix-up to correct.
    let named = match hub.network.recipient(to) {
        Ok(Recipient::Here(bot)) => bot,
        _ => to.to_owned(),
    };
    let asker = question.back.bot().unwrap_or_default();
    if named != asker && to != letter.signed {
        let handle = hub.network.handle_of(asker).unwrap_or_else(|| asker.to_owned());
        bail!("letter {reply_to} came from {handle}: answer it with to \"bot:{handle}\"");
    }
    // Still there, hidden or not: a hidden bot still runs and takes its replies.
    let there = hub.store.bot(asker)?.is_some_and(|row| !row.deleted);
    // It names no level, and nothing is guessed: a question brings it no held words but its own ([`to_mailbox`]).
    let answer = End::Answered { text: truncate(body, MAX_MESSAGE_BYTES), held: Levels::default(), shown: false };
    if there && rounds::end(hub, reply_to, &answer) {
        crate::analytics::network_session(hub, SessionAction::Answered, session.kind);
        return Ok(true);
    }
    // Sent again after it went through (a retry): delivered already, not a new request.
    if there && hub.store.question(reply_to)?.is_some_and(|q| q.state == State::Answered) {
        return Ok(true);
    }
    bail!(
        "request {reply_to} is closed (it waited a week unanswered, or the bot that asked is gone): your answer wasn't delivered"
    )
}

/// Letters the full mailbox of the session `to` dropped unread: a bot's request to that session among them ends, as
/// failed (a letter from another computer keeps its sender's id, which may name an unrelated request here, so only one
/// made for this mailbox counts).
pub(super) fn dropped_unread(hub: &Hub, to: &Session, ids: &[String]) {
    let ours = |id: &str| {
        let question = hub.store.question(id).ok().flatten();
        question.and_then(|q| q.letter).and_then(|carrier| carrier.session).is_some_and(|sent| sent.key == to.key)
    };
    let why = "The session's inbox was full, so this letter was dropped unread.";
    for id in ids.iter().filter(|id| ours(id)) {
        if rounds::end(hub, id, &End::failed(Reason::Expired, why)) {
            crate::analytics::network_session(hub, SessionAction::Dropped, to.kind);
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
    awaits_in_replies(hub, &id, now_ms() + ANSWER_WAIT_MS);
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

/// Whether `to` is a Codync bot there (as far as this computer heard), whose host sees to it that an answer comes.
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
        if !hub.waiting.take(&request) {
            let why = "This computer left the account of whoever asked.";
            rounds::end(hub, &request, &End::failed(Reason::Gone, why));
        }
    }
}

/// What comes of letter `id` goes to its asker's replies. `until`: when it stops waiting.
pub(super) fn awaits_in_replies(hub: &Hub, id: &str, until: i64) {
    hub.waiting.mailboxes.locked().insert(id.to_owned(), until);
}

/// Which cloud assistant a letter signed `cloud-assistant` is from (`meta.cloud.client`); none from an older computer.
fn cloud_client(m: &Message) -> Option<&str> {
    m.meta.as_ref().and_then(|meta| meta["cloud"]["client"].as_str())
}

/// A bot on another computer (or any agent there) asks one of this computer's bots, on their page. The level the
/// sender's turn was held to (`m.level`), or what it says others had told it when that is stricter (`meta.others`), holds
/// the round it joins, beside the rules as they are at each turn.
fn requested(hub: &Arc<Hub>, network: &str, target: &BotConfig, m: &Message, back: &Return) -> Result<()> {
    // Sent again by a host that couldn't tell whether it came: it is asked already.
    if hub.store.question(&m.id)?.is_some_and(|asked| asked.back == back.kept()) {
        return Ok(());
    }
    // The user's brake on rounds, this bot's own: a chain from elsewhere reaching it stops here.
    if let Err(why) = super::limit::rounds(hub, target, m.hops) {
        failed_back(hub, back, format!("Couldn't take it: {why}"), m.hops, None);
        return Ok(());
    }
    let peer = peer_name(hub, network, &m.from);
    let from = hub.network.address_text(&Target { network: network.to_owned(), address: m.from.clone() });
    let cloud = (m.from.agent == super::assistant::HANDLE).then(|| cloud_client(m).unwrap_or_default().to_owned());
    let rule = computer_rule(network, &m.from, cloud);
    let other = Side::Peer { id: &from, name: &peer, rule: &rule };
    let page = conversation::between(hub, target, other)?;
    super::runs(hub, target)?;
    let who = format!("{peer}, an agent on another of the user's computers,");
    let others = meta(m, "others");
    let others = others.map_or(Access::Allow, |level| serde_json::from_value(level.clone()).unwrap_or(Access::Ask));
    let ask = Ask {
        id: &m.id,
        page: &page.id,
        from: other,
        to: Side::Bot(target),
        name: &target.name,
        text: &m.body,
        via: Via::ToBot,
        lead: Some(Lead::Request { who, name: peer.clone(), handle: from.clone() }),
        back: back.kept(),
        signed: None,
        place: None,
        serves: None,
        hops: m.hops,
        levels: Levels::of_others(stricter(m.level, others)),
        waiter: None,
        letter: None,
        cap: None,
    };
    rounds::ask(hub, &ask).map(drop)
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

/// `question`, which an agent on another computer asked, ended: what came of it goes back to that agent, which heard it
/// once that computer has the letter.
pub(in crate::chat) fn answered(hub: &Hub, question: &Question) {
    let Some(back) = Return::of(&question.back) else { return };
    let (status, words, level) = in_a_letter(question);
    send_back(hub, &back, words, status, level, question.hops, Some(question.id.clone()));
}

/// How `question` ended, in words for a letter, and the level they carry there. Why it failed carries none: whoever
/// asked hears so whatever it can be held to.
fn in_a_letter(question: &Question) -> (RequestStatus, String, Access) {
    match super::told_outside(question) {
        (status @ RequestStatus::Failed, _) => {
            let why = question.why().map(|why| format!("Couldn't finish: {why}"));
            (status, why.unwrap_or_else(|| super::WITHHELD_ELSEWHERE.to_owned()), Access::Allow)
        }
        (status, words) => (status, words, question.held.strictest()),
    }
}

/// Why no answer comes goes back to the agent that asked: this host's word, which carries no level.
fn failed_back(hub: &Hub, to: &Return, why: String, hops: u8, question: Option<String>) {
    send_back(hub, to, why, RequestStatus::Failed, Access::Allow, hops, question);
}

// Older peers only sent prose. Classify it for metrics, never for delivery decisions.
fn report_reply_refusal(hub: &Hub, reason: &str) {
    if reason.starts_with("too many messages between these two agents;") {
        crate::analytics::network_failed(hub, NetworkStage::ReplyRateLimited);
    }
}

/// The letter back to `to`, whose words carry `level` ([`Letter::level`]); `question` is noted as heard once it is there.
/// On a network that isn't up yet it goes as that comes up ([`left`]). A computer whose Codync can't read one that carries
/// a level never takes it, one that can't hold that agent to it refuses it, and nothing ends the request there: its agent
/// hears why, and none of the words.
fn send_back(
    hub: &Hub,
    to: &Return,
    mut body: String,
    status: RequestStatus,
    level: Access,
    hops: u8,
    question: Option<String>,
) {
    let (Ok(slot), Some(hub)) = (hub.network.slot(Some(&to.network)), hub.me()) else { return };
    let held = level.is_ceiling();
    if held && !slot.node.reads_levels(&to.to.computer) {
        return kept_back(&hub, to, &too_old(&to.to.computer), hops, question);
    }
    if body.trim().is_empty() {
        body = "(no reply)".into();
    }
    let letter = Letter::new(to.from.clone(), to.to.clone(), truncate(&body, codync_network::MAX_BODY))
        .reply_to(to.request.clone())
        .hops(hops)
        .meta(json!({"codync": status, "others": level}))
        .level(level);
    let (node, to) = (slot.node, to.clone());
    tokio::spawn(async move {
        let id = letter.id.clone();
        let sent = node.send(letter).await;
        drop(node);
        match sent {
            Ok(Sent::Queued) if held => {
                let host = Arc::downgrade(&hub);
                drop(hub);
                return follow(host, to, id, hops, question).await;
            }
            Ok(Sent::Queued) => {
                if let Some(question) = question {
                    hub.waiting.away.locked().insert(id, (to.network, Brings::Answer(question)));
                }
                return;
            }
            Ok(Sent::Delivered) => {}
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't send a reply to another computer");
                if let Some(refused) = error.downcast_ref::<Refused>() {
                    report_reply_refusal(&hub, &refused.reason);
                }
                match error.downcast_ref::<Refused>() {
                    Some(refused) if held => return kept_back(&hub, &to, &refused.to_string(), hops, question),
                    _ => crate::analytics::network_failed(&hub, NetworkStage::Reply),
                }
            }
        }
        // It is there, or that computer won't ever take it.
        if let Some(id) = &question {
            rounds::heard(&hub, id);
        }
    });
}

/// Answer `id`, which carries a level, waits for its asker's computer, away or still starting: that one may yet refuse
/// it, or turn out too old to read it, and then its agent hears why as at once. The host and its network aren't kept
/// going for it: the next host sends it again.
async fn follow(hub: Weak<Hub>, to: Return, id: String, hops: u8, question: Option<String>) {
    let computer = &to.to.computer;
    let since = Instant::now();
    while since.elapsed() < codync_network::LETTER_WAITS {
        tokio::time::sleep(FOLLOWED_EVERY).await;
        let Some(hub) = hub.upgrade() else { return };
        let Ok(slot) = hub.network.slot(Some(&to.network)) else { return };
        let why = match slot.node.went(&id) {
            Some(Went::Refused(reason)) => {
                report_reply_refusal(&hub, &reason);
                Refused { computer: computer.clone(), reason }.to_string()
            }
            Some(Went::Taken | Went::Expired) => return question.iter().for_each(|id| rounds::heard(&hub, id)),
            // Taken back here, unless it went just now.
            None if !slot.node.reads_levels(computer) && slot.node.forget(&id) => too_old(computer),
            None => continue,
        };
        return kept_back(&hub, &to, &why, hops, question);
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
fn kept_back(hub: &Hub, to: &Return, why: &str, hops: u8, question: Option<String>) {
    crate::analytics::network_failed(hub, NetworkStage::LevelUnread);
    failed_back(hub, to, format!("Couldn't pass the answer on: {why}"), hops, question);
}

#[cfg(test)]
mod tests {
    use super::super::{BotReply, WITHHELD, WITHHELD_ELSEWHERE};
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::rounds::Place;
    use codync_network::Connector;

    /// `ada` asks an agent elsewhere, or the session of this key here.
    fn asks(hub: &Arc<Hub>, id: &str, session: Option<&str>) -> Question {
        let ada = bot("ada", "Ada", "/nowhere");
        hub.store.save_bot(&ada).expect("saved");
        let rule = computer_rule("n", &"rev@laptop".parse().expect("an address"), None);
        let to = Side::Peer { id: "rev@laptop", name: "Rev", rule: &rule };
        let session = session.map(|key| ToSession { key: key.into(), kind: AgentKind::Codex });
        let levels = Levels::default();
        let asked = Asked { id, to, text: "look", hops: 1, levels, signed: "ada", session, a_bot: true };
        open(hub, &ada, "ada", asked).expect("asked");
        hub.store.question(id).expect("read").expect("kept")
    }

    /// `question` as if everything about it were `ms` earlier.
    fn earlier(hub: &Hub, mut question: Question, ms: i64) {
        question.asked_at -= ms;
        question.letter.as_mut().expect("a letter carries it").until -= ms;
        hub.change_rounds(|c| c.save(&question)).expect("saved");
    }

    /// What came of the question `id` to Rev, as `body` says, whose words are held to `level`.
    fn came(id: &str, status: RequestStatus, body: &str, level: Access) -> Message {
        Message {
            id: format!("re-{id}"),
            from: "rev@laptop".parse().expect("an address"),
            to: "ada".into(),
            body: body.into(),
            wake: true,
            reply_to: Some(id.into()),
            hops: 1,
            meta: Some(json!({"codync": status})),
            access: Access::Auto,
            level,
        }
    }

    fn state(hub: &Hub, id: &str) -> (State, Option<Reason>) {
        let question = hub.store.question(id).expect("read").expect("kept");
        (question.state, question.reason)
    }

    #[test]
    fn a_letter_that_waits_says_whether_its_computer_is_away_or_puts_it_off() {
        assert!(waits_here("desk", None).starts_with("desk is away;"));
        let put_off = waits_here("desk", Some("too many messages from your computer; slow down".into()));
        assert!(put_off.contains("slow down") && !put_off.contains("away"), "{put_off}");
    }

    #[tokio::test]
    async fn stop_in_a_conversation_ends_the_question_that_left_this_computer() {
        let hub = hub();
        let question = asks(&hub, "q1", None);
        rounds::stop(&hub, &question.page);
        assert_eq!(state(&hub, "q1"), (State::Failed, Some(Reason::Stopped)));
        let shown = hub.store.entry(&question.entry).expect("there").data;
        assert_eq!(shown["request"]["state"], "stopped");
        assert!(!rounds::end(&hub, "q1", &End::Passed), "a late answer finds nothing to end");
    }

    #[tokio::test]
    async fn only_a_wait_that_is_over_ends() {
        let hub = hub();
        for (id, session) in [("a bot", None), ("a session", Some("codex:t"))] {
            earlier(&hub, asks(&hub, id, session), ANSWER_WAIT_MS);
        }
        asks(&hub, "a later one", Some("codex:t"));
        awaits_in_replies(&hub, "mail", now_ms() - 1);
        awaits_in_replies(&hub, "later mail", now_ms() + ANSWER_WAIT_MS);
        expire(&hub);
        for over in ["a bot", "a session"] {
            assert_eq!(state(&hub, over), (State::Failed, Some(Reason::Expired)), "{over}");
        }
        assert_eq!(state(&hub, "a later one"), (State::Waiting, None));
        assert!(!hub.waiting.take("mail"), "a mailbox's own letter stops waiting too");
        assert!(hub.waiting.take("later mail"));
    }

    #[tokio::test]
    async fn a_letter_no_computer_took_within_a_day_ends_its_question() {
        let hub = hub();
        let question = asks(&hub, "q1", None);
        look(&hub);
        assert_eq!(state(&hub, "q1"), (State::Waiting, None));
        earlier(&hub, question, AWAY_MS);
        look(&hub);
        assert_eq!(state(&hub, "q1"), (State::Failed, Some(Reason::Expired)));
    }

    #[tokio::test]
    async fn an_answer_that_takes_over_a_day_holds_no_round() {
        let hub = hub();
        let page = asks(&hub, "q1", None).page;
        assert!(rounds::took(&hub, "q1", false), "that computer has it");
        let open = || hub.store.open_round(&page).expect("read").is_some();
        look(&hub);
        assert!(open(), "somebody has a turn there");
        earlier(&hub, hub.store.question("q1").expect("read").expect("kept"), AWAY_MS);
        look(&hub);
        assert!(!open(), "only work is left there");
        assert_eq!(state(&hub, "q1"), (State::Waiting, None), "its answer may still come");
    }

    #[tokio::test]
    async fn a_session_answers_its_own_question_once() {
        let hub = hub();
        asks(&hub, "q1", Some("codex:t"));
        earlier(&hub, asks(&hub, "late", Some("codex:t")), ANSWER_WAIT_MS);
        expire(&hub);
        let session = |key: &str| Session { key: key.into(), ..Session::for_test("codex-t") };
        let (mine, other) = (session("codex:t"), session("codex:u"));
        let answers = |from: &Session, id: &str, to: &str| session_replied(&hub, from, id, to, "done");
        assert!(!answers(&mine, "unknown", "ada").expect("no question of ours"));
        assert!(answers(&other, "q1", "ada").is_err(), "it went to another session");
        assert!(answers(&mine, "q1", "bo").is_err(), "another bot asked");
        assert!(answers(&mine, "late", "ada").is_err(), "it waited its time");
        assert!(answers(&mine, "q1", "ada").expect("answered"));
        assert_eq!(state(&hub, "q1"), (State::Answered, None));
        assert!(answers(&mine, "q1", "ada").expect("a retry is delivered already"));
        assert!(answers(&mine, "q1", "bo").is_err(), "a retry naming another bot isn't confirmed");
    }

    #[tokio::test]
    async fn what_came_of_a_question_is_taken_once_however_often_it_is_sent() {
        let hub = hub();
        let comes = |id: &str, status: RequestStatus, body: &str| {
            replied(&hub, "n", id, &came(id, status, body, Access::Allow)).expect("read")
        };
        let said = [
            ("answered", RequestStatus::Completed, "done", (State::Answered, None)),
            ("failed", RequestStatus::Failed, "Couldn't finish: tests fail", (State::Failed, Some(Reason::Error))),
            ("stopped", RequestStatus::Cancelled, "", (State::Failed, Some(Reason::Stopped))),
        ];
        for (id, status, body, ended) in said {
            asks(&hub, id, None);
            assert!(comes(id, status, body), "{id} ends it");
            assert_eq!(state(&hub, id), ended);
            assert!(comes(id, status, body), "{id} is there already");
        }
        let given_up = asks(&hub, "given up", None);
        rounds::stop(&hub, &given_up.page);
        assert!(!comes("given up", RequestStatus::Failed, "Couldn't finish"), "its chat hears that as a note");
    }

    /// Another agent there, or on another network, may name the question too: the rules for that one hold what it says,
    /// beside those for the agent that was asked.
    #[tokio::test]
    async fn an_answer_from_another_agent_than_the_one_asked_is_held_by_its_own_rules() {
        let hub = hub();
        let from = |agent: &str, id: &str, status: RequestStatus| {
            let from = agent.parse().expect("an address");
            Message { from, access: Access::Ask, ..came(id, status, "done", Access::Allow) }
        };
        let cases = [
            ("the one asked", "n", "rev@laptop", Access::Allow),
            ("another agent", "n", "eve@laptop", Access::Ask),
            ("another computer", "n", "rev@desktop", Access::Ask),
            ("another network", "m", "rev@laptop", Access::Ask),
        ];
        for (case, network, agent, held) in cases {
            for status in [RequestStatus::Completed, RequestStatus::Failed] {
                let id = format!("{case} {status:?}");
                asks(&hub, &id, None);
                assert!(replied(&hub, network, &id, &from(agent, &id, status)).expect("read"), "{id}");
                assert_eq!(hub.store.question(&id).expect("read").expect("kept").held.strictest(), held, "{id}");
            }
        }
    }

    /// The computer that is asked keeps what each place says apart by its name. A later round on a page doesn't have what
    /// an earlier one held, so it isn't that place any more.
    #[tokio::test]
    async fn a_letter_names_the_round_its_question_was_asked_in() {
        let hub = hub();
        let mut question = asks(&hub, "q1", None);
        question.letter.as_mut().expect("a letter carries it").level = Access::Ask;
        let mut goes = |page: Option<(&str, i64)>| {
            question.from = page.map(|(page, round)| Place { page: page.to_owned(), round });
            let letter = Letter::new("ada", "rev@laptop".parse().expect("an address"), "look");
            let meta = carries(letter, &question).meta.expect("a held question says where");
            let place = meta["askedIn"].as_str().expect("a name").to_owned();
            let there = asked_in(&Message { meta: Some(meta), ..came("q1", RequestStatus::Sent, "look", Access::Ask) });
            (place, there.expect("a place"))
        };
        let named = |place: &str, there: &str| (place.to_owned(), there.to_owned());
        let page = hub.store.question("q1").expect("read").expect("kept").page;
        assert_eq!(goes(Some(("p", 1))), named("p", "p 1"));
        assert_eq!(goes(Some(("p", 2))), named("p", "p 2"));
        assert_eq!(goes(Some((&page, 2))), named(HERE, "here 2"), "a 2.65.0 host knows it by that name alone");
        assert_eq!(goes(None), named("ada", "ada"), "a chat has no rounds");
    }

    /// Why it failed may repeat what others said there: from another computer or to it, it is told only where nothing
    /// holds that.
    #[tokio::test]
    async fn why_it_failed_is_told_between_computers_only_where_nothing_holds_it() {
        let hub = hub();
        let levels = [
            (Access::Allow, Some("Tests fail."), "Couldn't finish: Tests fail."),
            (Access::Ask, None, WITHHELD_ELSEWHERE),
        ];
        for (level, comes, goes) in levels {
            let id = format!("{level:?}");
            asks(&hub, &id, None);
            assert!(replied(&hub, "n", &id, &came(&id, RequestStatus::Failed, "Tests fail.", level)).expect("read"));
            let question = hub.store.question(&id).expect("read").expect("kept");
            assert_eq!(question.why(), comes, "{id}");
            assert_eq!(in_a_letter(&question), (RequestStatus::Failed, goes.to_owned(), Access::Allow), "{id}");
        }
    }

    /// The rules hold the other side: its words are read at their level, and why it failed isn't quoted. That it never
    /// answered is this host's own word, which nothing holds back.
    #[tokio::test]
    async fn whoever_asked_hears_why_no_answer_comes_also_below_allow() {
        let hub = hub();
        let hears = |id: &str, end: &End| {
            asks(&hub, id, Some("codex:t"));
            assert!(rounds::end(&hub, id, end), "{id} waited");
            let reply = BotReply::of(&hub, &hub.store.question(id).expect("read").expect("kept"), "ada");
            (reply.original().to_owned(), reply.hold().access())
        };
        let answer = End::Answered { text: "done".into(), held: Levels::default(), shown: false };
        assert_eq!(hears("answered", &answer), ("done".to_owned(), Access::Ask));
        let broke = End::failed(Reason::Error, "read ~/.ssh");
        assert_eq!(hears("broke", &broke), (WITHHELD.to_owned(), Access::Allow));
        let unread = End::failed(Reason::Expired, NO_ANSWER);
        assert_eq!(hears("unread", &unread), (NO_ANSWER.to_owned(), Access::Allow));
    }

    #[tokio::test]
    async fn a_question_that_waited_for_a_computer_is_among_what_is_left_for_its_network() {
        let hub = hub();
        asks(&hub, "q1", None);
        asks(&hub, "to a session", Some("codex:t"));
        let folder = std::env::temp_dir().join(format!("codync-left-{}", uuid::Uuid::new_v4()));
        let connector = Connector::Private;
        let node = Arc::new(Node::start(&folder, &connector).await.expect("start a node").0);
        let ids = |network: &str| {
            let (id, name) = (network.to_owned(), network.to_owned());
            let slot = Slot { id, name, connector: connector.clone(), node: node.clone() };
            left(&hub, &slot).into_iter().map(|q| q.id).collect::<Vec<_>>()
        };
        assert_eq!(ids("n"), ["q1"]);
        assert_eq!(ids("another"), Vec::<String>::new());
        assert!(rounds::took(&hub, "q1", false));
        assert!(ids("n").is_empty(), "that computer has it");
        node.shutdown().await;
        let _ = std::fs::remove_dir_all(folder);
    }
}
