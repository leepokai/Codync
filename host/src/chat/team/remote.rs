//! Bot messages to and from the user's other computers, over codync-network. A question to a bot elsewhere is a letter to
//! its address (`reviewer@desk`); what comes of it is a letter back that names it in `reply_to`, with `meta.codync`
//! saying how it ended. Agents that aren't Codync bots (a Claude Code session, a terminal) use the same letters, and a
//! bot's question to a session on this computer waits for that session's answer the same way.
//!
//! The questions are kept with every other one (`store::rounds::Question::letter`), so an answer finds its own whenever
//! it comes. Only a letter that waits for a computer that is away is this host's alone (its network's outbox): how it
//! went is looked at now and then ([`look`]), and the next host sends it again ([`left`]).

use super::conversation;
use super::{MAX_MESSAGE_BYTES, RequestStatus, Side, visible_bot};
use crate::LockExt;
use crate::analytics::{NetworkStage, SessionAction};
use crate::chat::group::held_at;
use crate::chat::rounds::{self, Ask, End};
use crate::chat::work::thread_reply;
use crate::hub::Hub;
use crate::network::sessions::{Mail, Session};
use crate::network::{Recipient, Target};
use crate::store::rounds::{Back, Lead, Letter as Carrier, Question, Reason, State, ToSession, Via};
use crate::store::{BotConfig, EntryKind, Lane, PeerRule, now_ms};
use anyhow::{Result, anyhow, bail};
use codync_agent::acp::truncate;
use codync_network::{Access, AgentKind};
use codync_network::{Address, Letter, Message, Node, Sent, Went};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// The letters this host has under way beside what the store keeps of them.
#[derive(Default)]
pub struct Waiting {
    /// Those a mailbox here (a cloud assistant's, a session's) sent to other computers, by id, until their outcome
    /// comes back, each with when it stops waiting (Unix ms): an agent that isn't a Codync bot may never answer. `None`
    /// for a bot, which always does.
    mailboxes: Mutex<HashMap<String, Option<i64>>>,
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

/// How long a request to an agent that isn't a Codync bot waits for its answer.
const SESSION_WAIT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// How long a letter waits for a computer that is away, as its network's outbox keeps it.
const AWAY_MS: i64 = 24 * 60 * 60 * 1000;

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
        all.extract_if(|_, until| until.is_some_and(|until| until <= now)).map(|(id, _)| id).collect()
    }
}

/// Ends requests whose wait ran out, every hour, so one to a session that never answers doesn't wait on in the asker's
/// chat until the next request comes.
pub(crate) async fn expire_loop(hub: Arc<Hub>) {
    let mut timer = tokio::time::interval(std::time::Duration::from_hours(1));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        expire(&hub);
    }
}

/// The questions that are open, or none where they can't be read.
fn open_questions(hub: &Hub) -> Vec<Question> {
    hub.store.open_questions().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the questions that letters carry");
        Vec::new()
    })
}

/// Ends the requests that waited their full time for an agent that never answered, as failed.
fn expire(hub: &Hub) {
    let now = now_ms();
    for id in hub.waiting.expired(now) {
        super::assistant::answered(hub, &id, Err(NO_ANSWER.to_owned()));
    }
    for question in open_questions(hub).iter().filter(|q| q.waits()) {
        let Some(carrier) = question.letter.as_ref().filter(|c| c.until.is_some_and(|until| until <= now)) else {
            continue;
        };
        if rounds::end(hub, &question.id, &End::failed(Reason::Expired, NO_ANSWER))
            && let Some(session) = &carrier.session
        {
            crate::analytics::network_session(hub, SessionAction::Expired, session.kind);
        }
    }
}

/// When a request to `to` stops waiting: never for a Codync bot.
fn wait_until(hub: &Hub, to: &Target) -> Option<i64> {
    (!offers_bot(hub, to)).then(|| now_ms() + SESSION_WAIT_MS)
}

/// How the letters went that waited for a computer that was away, and an end to what no computer took within a day.
pub(in crate::chat) fn look(hub: &Hub) {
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
            (Brings::Answer(question), _) => rounds::heard(hub, &[question], &[]),
        }
    }
    let old = now_ms() - AWAY_MS;
    for question in open_questions(hub) {
        if question.waits() {
            if leaves(&question) && !question.begun && question.asked_at <= old {
                rounds::end(hub, &question.id, &End::failed(Reason::Expired, STAYED_AWAY));
            }
        } else if matches!(question.back, Back::Computer { .. }) && question.ended_at.is_some_and(|at| at <= old) {
            rounds::heard(hub, &[question.id], &[]);
        }
    }
}

/// Whether a letter takes `question` to another computer.
fn leaves(question: &Question) -> bool {
    question.letter.as_ref().is_some_and(|carrier| carrier.session.is_none())
}

/// Where the outcome of a request from another computer goes.
struct Return {
    /// The network the request came through (`network::Slot::id`).
    network: String,
    to: Address,
    request: String,
    /// The answering bot's address name when the request came.
    from: String,
}

impl Return {
    /// As the question keeps it.
    fn kept(&self) -> Back {
        Back::Computer {
            network: self.network.clone(),
            address: self.to.to_string(),
            letter: self.request.clone(),
            signed: self.from.clone(),
        }
    }

    fn of(back: &Back) -> Option<Self> {
        let Back::Computer { network, address, letter, signed } = back else { return None };
        let to = address.parse().ok()?;
        Some(Self { network: network.clone(), to, request: letter.clone(), from: signed.clone() })
    }
}

/// What the last host couldn't hand to a computer on `network`: questions it never took, answers it never got. Read
/// before the network is up here, so nothing of this host's own is among them.
pub(crate) fn left(hub: &Hub, network: &str) -> Vec<Question> {
    let there = |q: &Question| {
        if q.waits() {
            leaves(q) && !q.begun && target_of(hub, q).is_some_and(|to| to.network == network)
        } else {
            Return::of(&q.back).is_some_and(|back| back.network == network)
        }
    };
    open_questions(hub).into_iter().filter(there).collect()
}

/// The agent elsewhere that `question` is for, as its page keeps it.
fn target_of(hub: &Hub, question: &Question) -> Option<Target> {
    let rule = conversation::get(&hub.store, &question.page)?.conversation?.peer?.rule?;
    let PeerRule::Computer { network, computer, agent, .. } = rule else { return None };
    Some(Target { network, address: Address { agent, computer } })
}

/// Sends what the last host left ([`left`]): a question under its own id, so a computer that has it already takes it
/// once, and an answer.
fn send_again(hub: &Arc<Hub>, question: &Question) {
    if !question.waits() {
        return answered(hub, question);
    }
    let letter = target_of(hub, question).and_then(|to| {
        let node = hub.network.slot(Some(&to.network)).ok()?.node;
        let from = hub.network.handle_of(question.back.bot()?)?;
        let asked = hub.store.entry(&question.entry)?;
        let letter = Letter::new(from, to.address, asked.data["text"].as_str()?);
        let letter = Letter { id: question.id.clone(), ..letter }.hops(question.hops).level(held_at(&asked));
        Some((to.network, node, letter))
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
        && replied(hub, id, m)?
    {
        return Ok(());
    }
    let back = Return { network: network.to_owned(), to: m.from.clone(), request: m.id.clone(), from: m.to.clone() };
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
            send_back(hub, &back, format!("Couldn't take it: {error:#}"), RequestStatus::Failed, m.hops, None);
        }
    })
}

/// Whether letter `m` was what came of request `id`, one of this computer's: a mailbox's, or a bot's or thread's
/// question, which it ends. One that came of a question given up meanwhile isn't.
fn replied(hub: &Hub, id: &str, m: &Message) -> Result<bool> {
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
    let end = match status {
        Some(RequestStatus::Cancelled) => {
            let why = format!("{} was stopped before finishing. Partial work may have happened.", question.name);
            End::failed(Reason::Stopped, why)
        }
        Some(RequestStatus::Failed) => End::failed(Reason::Error, &m.body),
        // An answer, also from an agent that isn't a Codync bot (it sends no `meta`), held to what this computer's
        // rules let the other computer do as it came in.
        _ => End::Answered { text: truncate(&m.body, MAX_MESSAGE_BYTES), held: m.access, shown: false },
    };
    if rounds::end_after(hub, id, &end, m.hops) {
        return Ok(true);
    }
    // Taken back before it went, and yet it did.
    if question.reason == Some(Reason::Stopped) && !question.begun {
        crate::analytics::network_failed(hub, NetworkStage::TakenBackAnswered);
    }
    // What it has already, sent again by a host that couldn't tell.
    Ok(matches!(question.state, State::Answered | State::Passed))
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
            send_back(hub, back, format!("Couldn't take it: {error:#}"), RequestStatus::Failed, m.hops, None);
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

/// What a turn of one of this computer's bots asks an agent that isn't one of them.
struct Asked<'a> {
    id: &'a str,
    /// Its address, how it is shown, and who it is to the access rules.
    to: Side<'a>,
    text: &'a str,
    hops: u8,
    /// The level the asking turn was held to, which holds the round it joins.
    level: Access,
    carrier: Carrier,
}

/// Asks it on `source`'s page with that agent, for `turn`'s running turn. Before the letter goes: an answer can come
/// before the send returns.
fn open(hub: &Hub, source: &BotConfig, turn: &str, asked: Asked<'_>) -> Result<()> {
    let Asked { id, to, text, hops, level, carrier } = asked;
    let page = conversation::between(hub, source, to)?;
    let asker = thread_reply::asking(hub, turn);
    // A thread waits only for a Codync bot, which always answers; an answer that comes from another still goes to it.
    let waits = asker.is_some() && carrier.until.is_none();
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
        back: asker.map_or_else(|| Back::Bot { bot: source.id.clone() }, Back::Thread),
        place: place.as_deref(),
        serves,
        hops,
        level,
        waiter: waits.then(|| turn.to_owned()),
        letter: Some(carrier),
        cap: None,
    };
    super::asked(hub, source, &ask).map(drop)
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
    let hops = super::hops(hub, source, turn, None)?;
    // The level this turn is held to travels with the letter: the other computer holds its fork to the stricter of it
    // and its own rule for this bot (docs/features/conversations.md#sending-on-from-a-held-side-session).
    let level = hub.ceilings.carried(turn);
    let letter = Letter::new(from, to.address.clone(), message).hops(hops).level(level);
    let (id, address, computer) = (letter.id.clone(), hub.network.address_text(to), letter.to.computer.clone());
    let peer = peer_name(hub, &to.network, &letter.to);
    expire(hub);
    let rule = computer_rule(&to.network, &letter.to, None);
    let carrier = Carrier { away: false, session: None, until: wait_until(hub, to) };
    let to_peer = Side::Peer { id: &address, name: &peer, rule: &rule };
    open(hub, source, turn, Asked { id: &id, to: to_peer, text: message, hops, level, carrier })?;
    let said = match hand_over(hub, &to.network, &node, letter).await {
        Ok(Sent::Delivered) => format!("Queued on {computer}."),
        Ok(Sent::Queued) => format!("{computer} is away; it gets this when it's back (within a day)."),
        Err(error) => {
            rounds::refused(hub, &id, &error);
            return Err(error);
        }
    };
    Ok(json!({
        "requestId": id, "botId": address, "name": peer, "status": RequestStatus::Queued,
        "note": format!("{said} The reply comes back to you as a new turn where you asked: don't wait or poll for it."),
    }))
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
    // Checked like any request (turn, usage brake).
    let hops = super::hops(hub, source, turn, None)?;
    let id = uuid::Uuid::new_v4().to_string();
    // Signed with the bot's id, which no rename or restart changes, so an answer always finds it.
    let from = source.id.clone();
    let session = Some(ToSession { key: to.key.clone(), signed: from.clone(), kind: to.kind });
    // A session may never answer: the question stops waiting after a while.
    let carrier = Carrier { away: false, session, until: Some(now_ms() + SESSION_WAIT_MS) };
    let rule = PeerRule::Sender { from: crate::access::Sender::Session(to.address.clone()).word() };
    let peer = Side::Peer { id: &to.address, name: &to.address, rule: &rule };
    // Either failure is the store refusing a write: one category, `ask_failed`.
    let failed = || crate::analytics::network_session(hub, SessionAction::AskFailed, to.kind);
    let asked = Asked { id: &id, to: peer, text: message, hops, level: Access::Allow, carrier };
    open(hub, source, turn, asked).inspect_err(|_| failed())?;
    if let Err(error) = super::mailbox::post(hub, to, Mail::new(Some(&id), &from, message, None)) {
        failed();
        rounds::refused(hub, &id, &error);
        return Err(error);
    }
    crate::analytics::network_session(hub, SessionAction::Asked, to.kind);
    rounds::took(hub, &id, false);
    Ok(json!({
        "requestId": id, "botId": to.address, "status": RequestStatus::Queued,
        "note": "Left in that coding agent's inbox: it reads its mail itself, so an answer may take a while or not come. If it answers, the reply comes back to you as a new turn where you asked: don't wait or poll for it.",
    }))
}

/// A session here answers `reply_to`: when that is a bot's request to it, the bot gets the answer
/// as its reply turn. False when it isn't one.
pub(super) fn session_replied(hub: &Hub, session: &Session, reply_to: &str, to: &str, body: &str) -> Result<bool> {
    let Some(question) = hub.store.question(reply_to)? else { return Ok(false) };
    let Some(sent) = question.letter.as_ref().and_then(|carrier| carrier.session.as_ref()) else { return Ok(false) };
    if sent.key != session.key {
        bail!("letter {reply_to} went to another session: only that session can answer it");
    }
    // By the bot's id, its address now, or the one its letter was signed with; another bot's is a mix-up to correct.
    let named = match hub.network.recipient(to) {
        Ok(Recipient::Here(bot)) => bot,
        _ => to.to_owned(),
    };
    let asker = question.back.bot().unwrap_or_default();
    if named != asker && to != sent.signed {
        let handle = hub.network.handle_of(asker).unwrap_or_else(|| asker.to_owned());
        bail!("letter {reply_to} came from {handle}: answer it with to \"bot:{handle}\"");
    }
    // Still there, hidden or not: a hidden bot still runs and takes its replies.
    let there = hub.store.bot(asker)?.is_some_and(|row| !row.deleted);
    let answer = End::Answered { text: truncate(body, MAX_MESSAGE_BYTES), held: Access::Allow, shown: false };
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
    awaits_in_replies(hub, &id, wait_until(hub, to));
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
        if !hub.waiting.take(&request) {
            let why = "This computer left the account of whoever asked.";
            rounds::end(hub, &request, &End::failed(Reason::Gone, why));
        }
    }
}

/// What comes of letter `id` goes to its asker's replies. `until`: when it stops waiting (`wait_until`).
pub(super) fn awaits_in_replies(hub: &Hub, id: &str, until: Option<i64>) {
    hub.waiting.mailboxes.locked().insert(id.to_owned(), until);
}

/// Which cloud assistant a letter signed `cloud-assistant` is from (`meta.cloud.client`); none from an older computer.
fn cloud_client(m: &Message) -> Option<&str> {
    m.meta.as_ref().and_then(|meta| meta["cloud"]["client"].as_str())
}

/// A bot on another computer (or any agent there) asks one of this computer's bots, on their page. The level the
/// sender's turn was held to (`m.level`) holds the round it joins, beside the rules as they are at each turn.
fn requested(hub: &Arc<Hub>, network: &str, target: &BotConfig, m: &Message, back: &Return) -> Result<()> {
    // Sent again by a host that couldn't tell whether it came: it is asked already.
    if hub.store.question(&m.id)?.is_some_and(|asked| asked.back == back.kept()) {
        return Ok(());
    }
    // The user's brake on rounds, this bot's own: a chain from elsewhere reaching it stops here.
    if let Err(why) = super::limit::rounds(hub, target, m.hops) {
        send_back(hub, back, format!("Couldn't take it: {why}"), RequestStatus::Failed, m.hops, None);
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
        place: None,
        serves: None,
        hops: m.hops,
        level: m.level,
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
    let (status, words) = super::told_outside(question);
    let words = if status == RequestStatus::Failed { format!("Couldn't finish: {words}") } else { words };
    send_back(hub, &back, words, status, question.hops, Some(question.id.clone()));
}

/// The letter back to `to`; `question` is noted as heard once it is there. On a network that isn't up yet it goes as
/// that comes up ([`left`]).
fn send_back(hub: &Hub, to: &Return, mut body: String, status: RequestStatus, hops: u8, question: Option<String>) {
    let (Ok(slot), Some(hub)) = (hub.network.slot(Some(&to.network)), hub.me()) else { return };
    let (node, network) = (slot.node, to.network.clone());
    if body.trim().is_empty() {
        body = "(no reply)".into();
    }
    let letter = Letter::new(to.from.clone(), to.to.clone(), truncate(&body, codync_network::MAX_BODY))
        .reply_to(to.request.clone())
        .hops(hops)
        .meta(json!({"codync": status}));
    tokio::spawn(async move {
        let id = letter.id.clone();
        let sent = node.send(letter).await;
        if let Err(error) = &sent {
            tracing::warn!(error = format!("{error:#}"), "couldn't send a reply to another computer");
            crate::analytics::network_failed(&hub, NetworkStage::Reply);
        }
        let Some(question) = question else { return };
        if matches!(sent, Ok(Sent::Queued)) {
            hub.waiting.away.locked().insert(id, (network, Brings::Answer(question)));
        } else {
            // It is there, or that computer won't ever take it.
            rounds::heard(&hub, &[question], &[]);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::{BotReply, WITHHELD};
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    /// `ada` asks an agent elsewhere, or the session of this key here.
    fn asks(hub: &Arc<Hub>, id: &str, session: Option<&str>, until: Option<i64>) -> Question {
        let ada = bot("ada", "Ada", "/tmp");
        hub.store.save_bot(&ada).expect("saved");
        let rule = computer_rule("n", &"rev@laptop".parse().expect("an address"), None);
        let to = Side::Peer { id: "rev@laptop", name: "Rev", rule: &rule };
        let session = session.map(|key| ToSession { key: key.into(), signed: "ada".into(), kind: AgentKind::Codex });
        let carrier = Carrier { away: false, session, until };
        let asked = Asked { id, to, text: "look", hops: 1, level: Access::Allow, carrier };
        open(hub, &ada, "ada", asked).expect("asked");
        hub.store.question(id).expect("read").expect("kept")
    }

    fn state(hub: &Hub, id: &str) -> (State, Option<Reason>) {
        let question = hub.store.question(id).expect("read").expect("kept");
        (question.state, question.reason)
    }

    #[tokio::test]
    async fn stop_in_a_conversation_ends_the_question_that_left_this_computer() {
        let hub = hub();
        let question = asks(&hub, "q1", None, None);
        rounds::stop(&hub, &question.page);
        assert_eq!(state(&hub, "q1"), (State::Failed, Some(Reason::Stopped)));
        let shown = hub.store.entry(&question.entry).expect("there").data;
        assert_eq!(shown["request"]["status"], "cancelled");
        assert!(!rounds::end(&hub, "q1", &End::Passed), "a late answer finds nothing to end");
    }

    #[tokio::test]
    async fn only_a_wait_that_is_over_ends() {
        let hub = hub();
        asks(&hub, "bot", None, None);
        asks(&hub, "session", Some("codex:t"), Some(now_ms() - 1));
        asks(&hub, "later", Some("codex:t"), Some(now_ms() + SESSION_WAIT_MS));
        awaits_in_replies(&hub, "mail", Some(now_ms() - 1));
        awaits_in_replies(&hub, "mail to a bot", None);
        expire(&hub);
        assert_eq!(state(&hub, "session"), (State::Failed, Some(Reason::Expired)));
        for waiting in ["bot", "later"] {
            assert_eq!(state(&hub, waiting), (State::Waiting, None), "{waiting}");
        }
        assert!(!hub.waiting.take("mail"), "a mailbox's own letter stops waiting too");
        assert!(hub.waiting.take("mail to a bot"), "a bot always answers");
    }

    #[tokio::test]
    async fn a_letter_no_computer_took_within_a_day_ends_its_question() {
        let hub = hub();
        let mut question = asks(&hub, "q1", None, None);
        look(&hub);
        assert_eq!(state(&hub, "q1"), (State::Waiting, None));
        question.asked_at -= AWAY_MS;
        hub.change_rounds(|c| c.save(&question)).expect("saved");
        look(&hub);
        assert_eq!(state(&hub, "q1"), (State::Failed, Some(Reason::Expired)));
    }

    #[tokio::test]
    async fn a_session_answers_its_own_question_once() {
        let hub = hub();
        asks(&hub, "q1", Some("codex:t"), None);
        asks(&hub, "late", Some("codex:t"), Some(now_ms() - 1));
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

    /// The rules hold the other side: its words are read at their level, and why it failed isn't quoted. That it never
    /// answered is this host's own word, which nothing holds back.
    #[tokio::test]
    async fn whoever_asked_hears_why_no_answer_comes_also_below_allow() {
        let hub = hub();
        let hears = |id: &str, end: &End| {
            asks(&hub, id, Some("codex:t"), None);
            assert!(rounds::end(&hub, id, end), "{id} waited");
            let reply = BotReply::of(&hub, &hub.store.question(id).expect("read").expect("kept"), "ada");
            (reply.original().to_owned(), reply.hold().access())
        };
        let answer = End::Answered { text: "done".into(), held: Access::Allow, shown: false };
        assert_eq!(hears("answered", &answer), ("done".to_owned(), Access::Ask));
        let broke = End::failed(Reason::Error, "read ~/.ssh");
        assert_eq!(hears("broke", &broke), (WITHHELD.to_owned(), Access::Allow));
        let unread = End::failed(Reason::Expired, NO_ANSWER);
        assert_eq!(hears("unread", &unread), (NO_ANSWER.to_owned(), Access::Allow));
    }

    #[tokio::test]
    async fn a_question_that_waited_for_a_computer_is_among_what_is_left_for_its_network() {
        let hub = hub();
        let mut question = asks(&hub, "q1", None, None);
        asks(&hub, "to a session", Some("codex:t"), None);
        let ids = |network: &str| left(&hub, network).into_iter().map(|q| q.id).collect::<Vec<_>>();
        assert_eq!(ids("n"), ["q1"]);
        assert_eq!(ids("another"), Vec::<String>::new());
        question.begun = true;
        hub.change_rounds(|c| c.save(&question)).expect("saved");
        assert!(ids("n").is_empty(), "that computer has it");
    }
}
