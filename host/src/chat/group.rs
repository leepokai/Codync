//! Group chats (Grok Bot's design): several bots and the user in one conversation.
//!
//! A group is a roster row (`BotKind::Group`) with a member list and its own
//! transcript, but no agent. When the user writes, the group runs a *room turn*:
//! rounds (as many as the group's `limits.groupRounds` allows, when on) in which the members answer one at a time, each
//! in its chat for the group ([`chats`]), another chat of the bot's beside its own, told what was said since it last
//! spoke. In the first round everyone answers unless
//! the user @-mentions someone; later rounds only ask the members another member
//! @-mentioned and who haven't spoken or been asked since. A member with nothing
//! to add says `(pass)`, and a round where nobody speaks ends the turn. A newer
//! message in the same lane (or Stop) moves the lane's epoch, which ends a running
//! room turn before its next speaker. A member's answer the room turn stopped
//! waiting for (overdue) gets a late room turn for who it @-mentions ([`rooms`]). A member also speaks up by itself
//! when the report of a task it started there, or a follow-up it set there, comes back ([`speak`]).
//!
//! Two bots' conversation (`chat::team::conversation`) is a group too: the user's room turn is one round (the bots
//! don't call each other by @-mention there), and a request from one wakes only the other.

pub mod chats;
mod rooms;
pub mod speak;
pub mod work;

use crate::agent::bot::{Cmd, NoticeStyle};
use crate::chat::team::Hold;
use crate::hub::Hub;
use crate::prompt::{Element, Tag};
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::{BotConfig, BotKind, Entry, EntryKind, Lane, LimitKey, Store};
use anyhow::{Result, anyhow, bail};
pub use rooms::Rooms;
use rooms::Turn;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

/// A member's turn that runs longer counts as a pass (a test shortens it: `Rooms::set_member_timeout`).
const MEMBER_TIMEOUT: Duration = Duration::from_mins(10);
/// Room lines a member is shown per turn.
const HISTORY_LINES: i64 = 24;
/// A bot's line in another member's prompt is clipped (the user's never is).
const LINE_CHARS: usize = 2000;
const PASS: &str = "(pass)";

/// What a member's turn in a room is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TurnKind {
    /// It answers the room.
    Room,
    /// It tells the room how tasks it started there went ([`speak`]).
    Report,
    /// A follow-up it set there came due ([`speak`]).
    FollowUp,
    /// It answers a member that spoke up by itself and @-mentioned it ([`speak`]).
    Mentioned,
    /// It takes up a request its conversation's other side sent.
    Request,
    /// It reads the reply to a request it sent from there.
    Reply,
    /// It answers a thread it started there (`ask_chat`).
    Question,
}

impl TurnKind {
    /// Whether only this turn delivers what it carries (a request, a reply, a thread's question): it runs however
    /// long it waited, where a room's or a report's turn gives way to a newer one or to the room moving on.
    pub const fn keeps_its_place(self) -> bool {
        matches!(self, Self::Request | Self::Reply | Self::Question)
    }
}

/// What a member's turn in a room is asked for.
pub struct Asked {
    pub kind: TurnKind,
    /// What the member speaks up about, before the room's lines: a report, a follow-up ([`speak`]).
    pub lead: Option<String>,
    /// The hops of what the turn answers (reports, a request, a reply): a task or message of it carries the chain on.
    pub hops: u8,
    /// What this computer's rules allow the sender of the text it works on: what holds the turn.
    pub hold: Hold,
    /// A report's or a reply's turn: the words as they came, for the one who waits for them when the turn says or
    /// submits nothing.
    pub fallback: Option<String>,
    /// A report's turn: the title of its task. Its thread may show the next one's by the time the words go home.
    pub title: Option<String>,
    /// A report's turn: its task didn't finish. The newest one's, when several came together.
    pub failed: bool,
    /// A request's turn: the request it takes up.
    pub request: Option<String>,
    /// A reply's turn: the request whose reply it delivers, kept to send again until the turn starts.
    pub delivers: Option<String>,
    /// A thread's question's turn: the question, whose row follows the turn (`work::ask_chat::taken`).
    pub question: Option<crate::chat::work::ask_chat::Question>,
}

impl Asked {
    const fn of(kind: TurnKind, lead: Option<String>, hops: u8) -> Self {
        Self {
            kind,
            lead,
            hops,
            hold: Hold::FREE,
            fallback: None,
            title: None,
            failed: false,
            request: None,
            delivers: None,
            question: None,
        }
    }

    const fn room() -> Self {
        Self::of(TurnKind::Room, None, 0)
    }

    const fn mentioned() -> Self {
        Self::of(TurnKind::Mentioned, None, 0)
    }

    const fn follow_up(prompt: String) -> Self {
        Self::of(TurnKind::FollowUp, Some(prompt), 0)
    }
}

/// One member's turn in a room, queued on its group chat's actor ([`chats`]).
pub struct GroupTurn {
    /// A local conversation whose request or reply can survive this host.
    pub local_conversation: bool,
    pub lane: Lane,
    pub asked: Asked,
    pub prompt: String,
    /// The newest message `prompt` shows (its `seq`): a reaction goes on what the member saw.
    pub shown: i64,
    /// The room turn that asked; a member skips it once a newer one started (see [`Rooms::current`]).
    pub epoch: u64,
    /// The group chat's session is new: the prompt shows the room's recent lines, not only those since it spoke.
    pub fresh: bool,
    /// The reply the room sees, or `None` for a pass.
    pub reply: oneshot::Sender<Result<Option<String>>>,
    /// The user's message the room turn answers: one a voice call carried makes the reply the call's (`chat::calls`).
    pub answers: Vec<String>,
}

/// Existing, distinct agent bots (not groups, not the group itself).
pub fn valid_members(store: &Store, group_id: &str, ids: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    for id in ids.iter().map(|i| i.trim()) {
        if id.is_empty() || id == group_id || out.iter().any(|o| o == id) {
            continue;
        }
        match store.bot(id)? {
            Some(row) if !row.deleted && row.config.kind == BotKind::Agent => out.push(id.to_owned()),
            Some(row) if row.config.is_group() => bail!("a group can't be a member of another group"),
            _ => {}
        }
    }
    if out.is_empty() {
        bail!("a group needs at least one bot");
    }
    Ok(out)
}

/// A group the user made whose members are exactly `members`.
pub fn with_members(store: &Store, members: &[String]) -> Result<Option<String>> {
    let mut wanted = members.to_vec();
    wanted.sort();
    Ok(store.bots()?.into_iter().find_map(|row| {
        let mut have = row.config.members.clone();
        have.sort();
        (!row.deleted && row.config.is_group() && row.config.conversation.is_none() && have == wanted)
            .then_some(row.config.id)
    }))
}

/// The user wrote in a group lane: start a room turn there (ending one still running, and dropping the members'
/// words that hadn't started).
pub fn start(hub: &Arc<Hub>, group: &BotConfig, lane: Lane) {
    // Every member's dreaming reads the user's words here, also a member that passes or isn't asked.
    for member in &group.members {
        let _ = hub.send_cmd(member, Cmd::DreamRecount);
    }
    let conversation = group.conversation.is_some();
    if conversation {
        crate::analytics::capture(hub, crate::analytics::Event::ConversationMessaged, serde_json::Map::new());
    }
    let (turn, dropped) = hub.groups.start(&lane, conversation);
    speak::dropped(hub, &group.id, dropped);
    if let Some(turn) = turn {
        spawn(hub, group.id.clone(), lane, turn);
    }
}

/// Stop in `group`: ends its room turn and the member turns in it ([`Rooms::stop`]), and drops the members' words
/// that hadn't started. In a conversation it cancels the requests there too.
pub fn stop(hub: &Hub, group: &str) {
    crate::chat::team::conversation::cancel(hub, group);
    let dropped = hub.groups.stop(group);
    let Ok(Some(row)) = hub.store.bot(group) else { return };
    if let Some(dropped) = dropped {
        speak::dropped(hub, group, dropped);
    } else if row.config.conversation.is_none() {
        // A conversation's actor can be working on a kept turn before this host has run a room turn.
        return;
    }
    for member in &row.config.members {
        let _ = hub.send_cmd(&chats::id(group, member), Cmd::CancelGroup { chat: group.to_owned() });
    }
}

/// Runs `turn` in the background, then the room turns that follow it ([`Rooms::ended`]).
fn spawn(hub: &Arc<Hub>, group_id: String, lane: Lane, turn: Turn) {
    let hub = hub.clone();
    tokio::spawn(async move {
        // The newest message each member was shown when last asked: what it passed on, it has seen.
        let mut asked: HashMap<String, i64> = HashMap::new();
        let mut turn = Some(turn);
        while let Some(mut t) = turn {
            let ran = match t.speak.take() {
                Some(words) => speak::run(&hub, &group_id, &lane, t.epoch, words, &mut asked).await,
                None => run(&hub, &group_id, &lane, &t, &mut asked).await,
            };
            if let Err(error) = ran {
                tracing::warn!(group = group_id, error = format!("{error:#}"), "room turn failed");
            }
            turn = hub.groups.ended(&lane, t.epoch);
        }
        crate::chat::team::conclusion::room_ended(&hub, &group_id);
    });
}

/// What an overdue member's turn comes to: dropped without a word when the turn never runs.
type LateAnswer = oneshot::Receiver<Result<Option<String>>>;

/// How a member's turn in a room went ([`ask_member`]).
enum Answer {
    Spoke(String),
    /// It passed.
    Silent,
    /// It couldn't be asked, or its turn failed, was cut off or never ran: it may not have seen what it was asked.
    Unheard,
    /// The room stopped waiting; its answer lands late, here as in the lane.
    Overdue(LateAnswer),
}

/// Asks `member` in `lane` for its turn (`asked`) and waits for it, at most the member timeout. A failed or cancelled
/// member turn is unheard; its error shows in the room.
async fn ask_member(
    hub: &Arc<Hub>,
    group: &BotConfig,
    lane: &Lane,
    epoch: u64,
    member: &BotConfig,
    what: Asked,
    asked: &mut HashMap<String, i64>,
) -> Result<Answer> {
    // Its group chat answers, so the member's own chat never holds the room up, nor the room the chat.
    let (chat, fresh) = match chats::ready(hub, group, member) {
        Ok(ready) => ready,
        Err(error) => {
            crate::analytics::errors::host_error!(
                hub,
                "couldn't ready a group chat",
                error: &error,
                group = group.id,
                member = member.id
            );
            let text = format!("{} couldn't answer here: {error:#}", member.name);
            let data = serde_json::json!({"text": text, "style": NoticeStyle::Error});
            hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&group.id), &data);
            return Ok(Answer::Unheard);
        }
    };
    let members = members(hub, group);
    // What it reads may raise its hold: worked out as its turn starts ([`refresh`]), from what is unread then.
    let (prompt, shown, _) = ask(hub, group, &members, member, lane, (fresh, what.hold), what.lead.as_deref())?;
    asked.insert(member.id.clone(), shown);
    let (reply, answer) = oneshot::channel();
    let kind = what.kind;
    let answers = if kind == TurnKind::Room { answers(&since_last_user_message(hub, lane)?) } else { Vec::new() };
    let group_turn = Box::new(GroupTurn {
        local_conversation: group.conversation.as_ref().is_some_and(|c| c.peer.is_none())
            && (kind != TurnKind::Request || !member.is_thread()) // A sibling request is tell_thread.
            && what.delivers.as_deref().is_none_or(|id| crate::chat::team::restart::local_reply(hub, id)),
        lane: lane.clone(),
        asked: what,
        prompt,
        shown,
        epoch,
        fresh,
        reply,
        answers,
    });
    if hub.send_cmd(&chat, Cmd::Group(group_turn)).is_err() {
        return Ok(Answer::Unheard);
    }
    let mut answer = answer;
    Ok(match tokio::time::timeout(hub.groups.member_timeout(), &mut answer).await {
        Ok(Ok(Ok(Some(text)))) => Answer::Spoke(text),
        Ok(Ok(Ok(None))) => Answer::Silent,
        // Its turn failed, or its group chat skipped or dropped it.
        Ok(_) => Answer::Unheard,
        // The room stops waiting, but the member's answer still lands in the lane.
        Err(_) => Answer::Overdue(answer),
    })
}

async fn run(hub: &Arc<Hub>, group_id: &str, lane: &Lane, turn: &Turn, asked: &mut HashMap<String, i64>) -> Result<()> {
    let mut replies = 0;
    let mut last_reply: Option<Reply> = None;
    // The group's limits (off by default): the room turn stops at the rounds or replies the user set.
    let limits = group(hub, group_id)?.limits;
    let (max_rounds, max_replies) = (limits.count(LimitKey::GroupRounds), limits.count(LimitKey::GroupReplies));
    let mut capped = None;
    'rounds: for round in 0.. {
        let group = group(hub, group_id)?;
        if round > 0 && group.conversation.is_some() {
            break;
        }
        let members = members(hub, &group);
        let since_user = since_last_user_message(hub, lane)?;
        let since_late = turn.late.map(|seq| hub.store.messages_after(lane, seq - 1, HISTORY_LINES)).transpose()?;
        let speaking = speakers(&members, &since_user, since_late.as_deref(), round, asked);
        if speaking.is_empty() {
            break;
        }
        if max_rounds.is_some_and(|max| round >= max) {
            capped = Some((LimitKey::GroupRounds, round));
            break;
        }
        let mut spoke = 0;
        for member in speaking {
            if !hub.groups.current(lane, turn.epoch) {
                return Ok(());
            }
            // A full room turn still reports its last reply.
            if max_replies.is_some_and(|max| replies >= max) {
                capped = Some((LimitKey::GroupReplies, replies));
                break 'rounds;
            }
            match ask_member(hub, &group, lane, turn.epoch, member, Asked::room(), asked).await? {
                Answer::Spoke(text) => {
                    spoke += 1;
                    replies += 1;
                    last_reply = Some(Reply::of(member, text));
                }
                // Only a room turn's late answer follows up who it @-mentions: a member speaking up by itself pulls
                // others in for one answer.
                Answer::Overdue(answer) => {
                    tokio::spawn(answered_late(hub.clone(), lane.clone(), member.clone(), answer));
                }
                Answer::Silent | Answer::Unheard => {}
            }
        }
        if spoke == 0 {
            break;
        }
    }
    if let Some((limit, at)) = capped {
        limited(hub, group_id, lane, limit, at);
    }
    last_reply.map_or(Ok(()), |reply| reply.alert(hub, group_id, AlertSource::Reply))
}

/// The room turn stopped at the group's limit with members still to answer: the room says so, and it's counted.
pub(super) fn limited(hub: &Hub, group_id: &str, lane: &Lane, limit: LimitKey, at: usize) {
    let text = match limit {
        LimitKey::GroupRounds => format!("The room stopped after {at} rounds, its limit in the group's settings."),
        _ => format!("The room stopped after {at} replies, its limit in the group's settings."),
    };
    let data = serde_json::json!({"text": text, "style": NoticeStyle::Info});
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(group_id), &data);
    let properties = serde_json::json!({"limit": limit, "at": at});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::GroupTurnLimited,
        properties.as_object().cloned().unwrap_or_default(),
    );
}

/// An overdue member's answer, which the room turn stopped waiting for: who it @-mentions gets a late room turn
/// ([`Rooms::late`]). The group's Stop, which drops the member's turn, ends this wait.
async fn answered_late(hub: Arc<Hub>, lane: Lane, member: BotConfig, answer: LateAnswer) {
    let Ok(Ok(Some(text))) = answer.await else { return };
    let Ok(group) = group(&hub, &lane.chat) else { return };
    if group.conversation.is_some() {
        return;
    }
    let named = named_by(&members(&hub, &group), &member.id, &text).next().is_some();
    // ponytail: the answer is placed by its `seq`, taken when it began streaming; a teammate that spoke while it
    // streamed counts as having seen it. Rare (an overdue answer's last few seconds); place by `rev` if it bites.
    if named && let Some(turn) = hub.groups.late(&lane, hub.store.last_spoke(&lane, &member.id)) {
        spawn(&hub, group.id, lane, turn);
    }
}

/// A member's reply in a room.
struct Reply {
    from: String,
    name: String,
    text: String,
}

impl Reply {
    fn of(member: &BotConfig, text: String) -> Self {
        Self { from: member.id.clone(), name: member.name.clone(), text }
    }

    /// The "done" push for the reply in the group.
    fn alert(&self, hub: &Hub, group_id: &str, source: AlertSource) -> Result<()> {
        if let Some(group) = hub.store.bot(group_id)?.map(|r| r.config) {
            let title = format!("{} · {}", self.name, group.name);
            let (title, reply) = (Words::Theirs(&title), Words::Theirs(&self.text));
            push::notify(hub, &group, Some(&self.from), title, reply, AlertKind::Done, source, None);
        }
        Ok(())
    }
}

/// A member's room turn starts: it shows the room as it is now, not as it was when the turn was queued (it may
/// have waited behind the member's overdue turn there).
pub fn refresh(hub: &Hub, turn: &mut GroupTurn, me: &str) -> Result<()> {
    let group = group(hub, &turn.lane.chat)?;
    let members = members(hub, &group);
    let me = members.iter().find(|m| m.id == me).ok_or_else(|| anyhow!("no longer in the group"))?;
    (turn.prompt, turn.shown, turn.asked.hold) =
        ask(hub, &group, &members, me, &turn.lane, (turn.fresh, turn.asked.hold), turn.asked.lead.as_deref())?;
    if turn.asked.kind == TurnKind::Room {
        turn.answers = answers(&since_last_user_message(hub, &turn.lane)?);
    }
    Ok(())
}

/// `hold` made as strict as every message in `lines`, which a side session is about to read, and those they quote: it
/// reads all their words, so its turn is held as each one is.
fn raised(hub: &Hub, lines: &[Entry], hold: Hold) -> Hold {
    let quotes = lines.iter().filter_map(|e| hub.store.entry(e.data["replyTo"]["id"].as_str()?));
    lines.iter().map(held_at).chain(quotes.map(|e| held_at(&e))).fold(hold, |h, at| h.joined(Hold::message(at)))
}

/// The messages in `lane` a turn of `me`'s shows: those since it last spoke; a `fresh` session, which knows nothing of
/// the room yet, reads the recent ones, said by it or not.
fn unread(hub: &Hub, lane: &Lane, me: &str, fresh: bool) -> Result<Vec<Entry>> {
    let covered = crate::chat::team::conclusion::covered(&hub.store, &lane.chat)?;
    let seen = if fresh { covered } else { covered.max(hub.store.last_spoke(lane, me)) };
    hub.store.messages_after(lane, seen, HISTORY_LINES)
}

pub(super) fn group(hub: &Hub, id: &str) -> Result<BotConfig> {
    Ok(hub.store.bot(id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("group deleted"))?.config)
}

/// `me`'s prompt for a turn in the room, and the newest message it shows (its `seq`). `fresh`: its group chat's
/// session is new; `hold`: what holds the turn, whose room lines show only words it may read. `lead`: what it speaks
/// up about ([`speak`]).
fn ask(
    hub: &Hub,
    group: &BotConfig,
    members: &[BotConfig],
    me: &BotConfig,
    lane: &Lane,
    (fresh, hold): (bool, Hold),
    lead: Option<&str>,
) -> Result<(String, i64, Hold)> {
    let shown = hub.store.messages_after(lane, 0, 1)?.last().map_or(0, |e| e.seq);
    let mut lines = unread(hub, lane, &me.id, fresh)?;
    if crate::chat::team::conversation::closed_to(hub, group, &me.id) {
        lines.retain(|e| e.data["author"].as_str().is_none_or(|author| author == me.id));
    }
    let hold = if group.conversation.is_some() { raised(hub, &lines, hold) } else { hold };
    Ok((member_prompt(hub, group, members, me, (&lines, hold), lead), shown, hold))
}

/// The skills any of the group's members has on: what a `/<id>` in the room can ask for.
pub(crate) fn members_skills(hub: &Hub, group: &BotConfig) -> Vec<String> {
    members(hub, group).into_iter().flat_map(|m| m.skills).collect()
}

pub(super) fn members(hub: &Hub, group: &BotConfig) -> Vec<BotConfig> {
    group
        .members
        .iter()
        .filter_map(|id| hub.store.bot(id).ok().flatten())
        .filter(|r| !r.deleted)
        .map(|r| r.config)
        .collect()
}

/// The lane's messages since the user last wrote there, that message included.
fn since_last_user_message(hub: &Hub, lane: &Lane) -> Result<Vec<Entry>> {
    let recent = hub.store.messages_after(lane, 0, HISTORY_LINES)?;
    let start = recent.iter().rposition(|e| e.kind == EntryKind::User.as_str()).unwrap_or(0);
    Ok(recent[start..].to_vec())
}

/// The user's message a room turn answers: the first of `since` (see [`since_last_user_message`]).
fn answers(since: &[Entry]) -> Vec<String> {
    since.first().filter(|e| e.kind == EntryKind::User.as_str()).map(|e| e.id.clone()).into_iter().collect()
}

/// Who speaks in `round`, each round starting one member later so the same bot doesn't always speak first. The
/// user's room turn asks who their message names (or everyone) first; a late one asks who the late answers name,
/// looking only at messages from the oldest of them on (`since_late`).
fn speakers<'a>(
    members: &'a [BotConfig],
    since_user: &[Entry],
    since_late: Option<&[Entry]>,
    round: usize,
    asked: &HashMap<String, i64>,
) -> Vec<&'a BotConfig> {
    let mut out = match since_late {
        Some(since) => cited(members, since, asked),
        None if round == 0 => responders(members, since_user),
        None => cited(members, since_user, asked),
    };
    if !out.is_empty() {
        let offset = round % out.len();
        out.rotate_left(offset);
    }
    out
}

/// Who answers the user: the members @-mentioned or replied to since the user's last message, or
/// everyone when nobody (or `@all` / `@everyone`) is.
fn responders<'a>(members: &'a [BotConfig], messages: &[Entry]) -> Vec<&'a BotConfig> {
    let texts: Vec<&str> = messages.iter().filter(|e| !work_line(e)).filter_map(|e| e.data["text"].as_str()).collect();
    let everyone = texts.iter().any(|t| names_everyone(t));
    let replied = |m: &BotConfig| messages.iter().any(|e| e.data["replyTo"]["author"] == m.id.as_str());
    let named: Vec<&BotConfig> = members.iter().filter(|m| replied(m) || texts.iter().any(|t| names(t, m))).collect();
    if everyone || named.is_empty() { members.iter().collect() } else { named }
}

/// Who answers in a later round: the members another member @-mentioned since the user's last
/// message (`@all` / `@everyone`: all the others) and who haven't spoken or been `asked` since.
/// Nobody, and the room turn ends: a member pulls a teammate in by naming it.
pub(super) fn cited<'a>(
    members: &'a [BotConfig],
    messages: &[Entry],
    asked: &HashMap<String, i64>,
) -> Vec<&'a BotConfig> {
    let mut cited_at: HashMap<&str, i64> = HashMap::new();
    // The newest message each member answered or passed on.
    let mut seen: HashMap<&str, i64> = asked.iter().map(|(id, seq)| (id.as_str(), *seq)).collect();
    for e in messages.iter().filter(|e| e.kind == EntryKind::Agent.as_str() && !work_line(e)) {
        let Some(author) = e.data["author"].as_str() else { continue };
        let at = seen.entry(author).or_default();
        *at = (*at).max(e.seq);
        for member in named_by(members, author, e.data["text"].as_str().unwrap_or_default()) {
            cited_at.insert(&member.id, e.seq);
        }
    }
    let pending = |m: &&BotConfig| {
        cited_at.get(m.id.as_str()).is_some_and(|cited| seen.get(m.id.as_str()).is_none_or(|seen| seen < cited))
    };
    members.iter().filter(pending).collect()
}

/// A member's line about a task it started here ([`work`]): the host's words, so its title or result never
/// @-mentions anyone into the room turn.
fn work_line(e: &Entry) -> bool {
    !e.data["groupTask"].is_null()
}

/// The members other than `author` that `text` @-mentions (all of them on `@all` / `@everyone`).
fn named_by<'a>(members: &'a [BotConfig], author: &str, text: &str) -> impl Iterator<Item = &'a BotConfig> {
    let everyone = names_everyone(text);
    members.iter().filter(move |m| m.id != author && (everyone || names(text, m)))
}

/// `@all` or `@everyone` in `text`.
fn names_everyone(text: &str) -> bool {
    mentions(text, "all") || mentions(text, "everyone")
}

/// `member` @-mentioned in `text`.
fn names(text: &str, member: &BotConfig) -> bool {
    handles(&member.name).iter().any(|h| mentions(text, h))
}

/// Ways to @-mention a bot: its full name, without spaces, or its first word (lowercased).
fn handles(name: &str) -> Vec<String> {
    let lower = name.trim().to_lowercase();
    let mut out = vec![lower.clone(), lower.split_whitespace().collect::<String>()];
    if let Some(first) = lower.split_whitespace().next() {
        out.push(first.to_owned());
    }
    out.retain(|h| !h.is_empty());
    out.dedup();
    out
}

/// `@handle` in `text`, not followed by more of a Latin word (`@al` isn't `@alice`).
/// CJK names are often followed straight by the message, so only ASCII letters end a match early.
fn mentions(text: &str, handle: &str) -> bool {
    let lower = text.to_lowercase();
    let needle = format!("@{handle}");
    lower
        .match_indices(&needle)
        .any(|(i, _)| lower[i + needle.len()..].chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_')))
}

/// How a side session talks in its conversation: guidance, not a limit (docs/features/conversations.md#round-limits).
// interface-text-ok: the agent reads it
const GUIDANCE: &str = "Each message here starts a turn on the other side: ask only what you can't go on without, \
answer in one message, send no thanks, acknowledgements or progress notes, and stop once you have what you need.";

// interface-text-ok: what the agent's turn begins with
fn member_prompt(
    hub: &Hub,
    group: &BotConfig,
    members: &[BotConfig],
    me: &BotConfig,
    (lines, hold): (&[Entry], Hold),
    lead: Option<&str>,
) -> String {
    let peers: Vec<&BotConfig> = members.iter().filter(|m| m.id != me.id).collect();
    let away = group.conversation.as_ref().and_then(|c| c.peer.as_ref());
    let peer_names = if let Some(peer) = away {
        peer.name.clone()
    } else if peers.is_empty() {
        "just the user".to_owned()
    } else {
        peers.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
    };
    let about = group.description.trim();
    let room = if about.is_empty() { format!("\"{}\"", group.name) } else { format!("\"{}\" — {about}", group.name) };
    let mut out =
        vec![format!("You are {}, one participant in a group chat ({room}) with the user and {peer_names}.", me.name)];
    if !peers.is_empty() {
        out.push("Other participants in the room:".into());
        for p in &peers {
            let about =
                if p.description.trim().is_empty() { String::new() } else { format!(" ({})", p.description.trim()) };
            out.push(format!("- {}{about}", p.name));
        }
    }
    let calls = if group.conversation.is_some() {
        format!(
            "This is your conversation with {peer_names}: its requests to you arrive here, and anything you send it \
             with send_message to bot:<id> answers the open one. @-mentions call no one here. {GUIDANCE} {}",
            crate::chat::team::conclusion::ask()
        )
    } else {
        "After this round, only the participants someone @-mentions answer again: @-mention another participant when \
         you need their answer or action, and only then."
            .to_owned()
    };
    // A group chat's session is a fork of the bot's own chat: it may answer from it, in a room or a conversation
    // whatever the other side's level (docs/features/conversations.md#who-talks-from-where).
    let private = "You may answer from what you know of your own chat with the user: share what the room or the \
                   request needs of it and no more.";
    out.push(format!(
        "You answer this room from your chat in this group: another chat of yours, beside your own chat with the \
         user, with your instructions, memory and tools. The room sees what you send with send_message to user and \
         send_file and the artifacts you publish, or your final reply when you send nothing. Keep it short and conversational. \
         {calls} If you have nothing new worth adding, reply exactly \"{PASS}\". \
         {private} Reactions are rare: react(emoji, to) only where a person would, \
         never to a question or a request, `to` naming whose newest message (\"user\" or a participant). With \
         nothing to add, a reaction and \"{PASS}\" agrees without a message. Each room_message carries its \
         message's id: send_message to user takes it as quote, send_file as reply_to."
    ));
    out.push(String::new());

    if let Some(work) = chats::work(hub, me) {
        out.push(work);
        out.push(String::new());
    }
    let room = Element::new(Tag::GroupChat).attr("name", &group.name).attr("with", &peer_names);
    let room = if lines.is_empty() {
        room.ours("No new messages in the room since your last turn.")
    } else {
        // A side session reads every word of its conversation: its turn is held as strictly as each ([`raised`]).
        let reading = group.conversation.is_none().then_some(hold);
        let withheld = lines.iter().filter(|e| !covers(reading, e)).count();
        if withheld > 0 {
            let properties = serde_json::json!({"count": withheld});
            let properties = properties.as_object().cloned().unwrap_or_default();
            crate::analytics::capture(hub, crate::analytics::Event::RoomWordsWithheld, properties);
        }
        let room = room.ours("New messages in the room (oldest first):");
        lines.iter().fold(room, |room, e| room.child(&line(hub, group, e, me, reading)))
    };
    out.push(room.to_string());
    out.push(String::new());
    match lead {
        Some(lead) if group.conversation.is_some() => {
            out.push(lead.to_owned());
            out.push(String::new());
            out.push(format!("It's your turn, {}.", me.name));
        }
        Some(lead) => {
            out.push(lead.to_owned());
            out.push(String::new());
            out.push(format!(
                "It's your turn, {}: nobody asked, you speak up about the above. Tell the room what matters of it, \
                 in your own words; @-mention a participant only when you need their answer or action (they answer \
                 this message once). Reply exactly \"{PASS}\" only when there is nothing worth telling.",
                me.name
            ));
        }
        None => out.push(format!(
            "It's your turn, {}. Reply to the room if you have something worth adding, or reply exactly \"{PASS}\" if you don't.",
            me.name
        )),
    }
    out.join("\n")
}

/// What a turn reads of a room message held further than it: that it is there, never its words, which wait for a turn
/// held as strictly.
// interface-text-ok: the agent reads it
const WITHHELD: &str = "(A message held to a lower level by the user's access rules: it gets a turn of its own.)";

/// Whether a room turn held by `reading` (none: a side session, which reads all of its conversation) may read the
/// words of room message `e`: held as strictly as the turn that wrote it ([`held_at`]).
fn covers(reading: Option<Hold>, e: &Entry) -> bool {
    let Some(hold) = reading else { return true };
    let access = hold.access();
    crate::access::stricter(held_at(e), access) == access
}

/// The level room message `e` is held to: that of the turn that wrote it; a word this host doesn't know is Ask.
fn held_at(e: &Entry) -> codync_network::Access {
    use crate::access::Level;
    use codync_network::Access;
    let word = e.data[crate::chat::work::level::FIELD].as_str();
    word.map_or(Access::Allow, |w| Level::parse(w).map_or(Access::Ask, Level::ceiling))
}

/// What the user's message `e` quotes (`replyTo`), as a turn held by `hold` reads it: of a message held further,
/// that it is there ([`WITHHELD`]).
fn quoted(hub: &Hub, e: &Entry, hold: Option<Hold>) -> serde_json::Value {
    let quote = &e.data["replyTo"];
    match quote["id"].as_str().and_then(|id| hub.store.entry(id)).filter(|of| !covers(hold, of)) {
        Some(of) => crate::chat::replies::quote_of(&of.id, quote["author"].as_str().unwrap_or_default(), WITHHELD),
        None => quote.clone(),
    }
}

/// A room line: a `<room_message>` with its message's id, which `send_message` and `send_file` take as `reply_to`,
/// and who said it (`user`, a participant, or `… (you)`); words `hold` doesn't cover show as [`WITHHELD`].
fn line(hub: &Hub, group: &BotConfig, e: &Entry, me: &BotConfig, hold: Option<Hold>) -> Element {
    let text = if covers(hold, e) { e.data["text"].as_str().unwrap_or_default() } else { WITHHELD };
    let reacted = crate::chat::reactions::describe(hub, e);
    let message = Element::new(Tag::RoomMessage).attr("id", &e.id);
    if e.kind == EntryKind::User.as_str() {
        // As in the member's own chat (its skills), with the files the group keeps.
        let root = crate::chat::uploads::root(group);
        let message = message.attr("from", "user");
        let message = message.children(crate::chat::replies::note(hub, &me.id, &quoted(hub, e, hold)).as_ref());
        let mut asked =
            crate::chat::prompt::of_message(&hub.store, crate::market::Askable::codync(&me.skills), &root, &e.data);
        asked.words.push_str(&reacted);
        return asked.within(message);
    }
    let author = e.data["author"].as_str().unwrap_or_default();
    let reply;
    let text = if group.conversation.is_some() && e.data["request"].is_null() {
        reply = crate::chat::team::conclusion::outward(text);
        &reply
    } else {
        text
    };
    let text = codync_agent::acp::truncate(text, LINE_CHARS);
    let from = if author == me.id {
        format!("{} (you)", me.name)
    } else {
        let away = group.conversation.as_ref().and_then(|c| c.peer.as_ref()).filter(|p| p.id == author);
        // A thread that is a side goes by its task's title as the other side may see it: its row has its bot's name.
        let side = || {
            let member = group.members.iter().any(|m| m == author);
            member.then(|| crate::chat::team::conversation::named_side(&hub.store, &group.id, author)).flatten()
        };
        away.map(|p| p.name.clone()).or_else(side).unwrap_or_else(|| hub.bot_name(author))
    };
    message.attr("from", from).data(&format!("{text}{reacted}"))
}

/// A member's final text is a pass (the room doesn't see it). The clients' step filters mirror this exact set
/// (`Entry+WorkingSteps.swift`, `steps.ts`), so it stays narrower than a routine's [`ends_in_pass`].
pub fn is_pass(text: &str) -> bool {
    let t = text.trim().trim_matches(|c: char| c == '"' || c == '.' || c == '*').to_lowercase();
    t.is_empty() || t == PASS || t == "pass"
}

/// What may close or wrap a pass: quotes, markdown emphasis, a full stop (`**(pass)**`, `(pass)。`).
const PASS_WRAP: &[char] = &['"', '\'', '*', '.', '!', '?', '。', '！', '？'];
/// What a parting pass may follow on its line: the end of a sentence, never a word or a list marker.
const SENTENCE_END: &[char] = &['.', '!', '?', '…', '。', '！', '？'];

/// A routine's final text is a pass when its last non-blank line is one, or ends a sentence with one: its prompt
/// asks for `(pass)` alone, and a quiet run that wrote a reason first ("Product newsletter, doesn't qualify. (pass)")
/// still says nothing. What came before stays in the run's trace. A status line that ends in the token
/// ("- lint (pass)") is a report, not a pass.
pub fn ends_in_pass(text: &str) -> bool {
    is_pass(text) || parting_pass(text).is_some()
}

/// Whether a reply is nothing but a pass, whatever closes or wraps it (`(pass)。`): it stays in the trace too, where
/// [`without_parting_pass`] would leave the user an empty reply.
pub fn only_passes(text: &str) -> bool {
    is_pass(text) || without_parting_pass(text).is_some_and(|said| said.is_empty())
}

/// `text` without the pass it closes with, for a reply that says something and then passes too ("Done. (pass)"): the
/// token goes with the quotes or emphasis around it alone, and what was said stays as written. `None`: it closes with
/// no pass.
pub fn without_parting_pass(text: &str) -> Option<String> {
    let at = parting_pass(text)?;
    let said = text[..at].trim_end_matches(wraps);
    // Emphasis or a quote that opened before the token closes after it: "**Done. (pass)**".
    let closing = if said.len() == at { &text[at + PASS.len()..] } else { "" };
    Some(said.trim_end().chars().chain(closing.chars().filter(|c| wraps(*c))).collect())
}

/// Where the pass that ends `text`'s last non-blank line starts: alone there, or after the end of a sentence.
fn parting_pass(text: &str) -> Option<usize> {
    let text = text.trim_end();
    let line = text.rfind('\n').map_or(0, |newline| newline + 1);
    let end = text.trim_end_matches(|c: char| c.is_whitespace() || PASS_WRAP.contains(&c)).len();
    let at = end.checked_sub(PASS.len()).filter(|at| *at >= line)?;
    if !text.get(at..end)?.eq_ignore_ascii_case(PASS) {
        return None;
    }
    let before = text[line..at].trim_end_matches(|c: char| c.is_whitespace() || wraps(c));
    (before.is_empty() || before.ends_with(SENTENCE_END)).then_some(at)
}

/// A quote or markdown emphasis.
fn wraps(c: char) -> bool {
    matches!(c, '"' | '\'' | '*')
}

#[cfg(test)]
mod tests;
