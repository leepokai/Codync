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
pub mod remote;
mod rooms;
pub mod space;
pub mod speak;
pub mod work;

use crate::agent::bot::{Cmd, NoticeStyle};
use crate::hub::Hub;
use crate::prompt::{Element, NoteKind, Tag};
use crate::remote::push::{self, AlertKind, AlertSource};
use crate::store::{BotConfig, BotKind, Entry, EntryKind, Lane, LimitKey, RemoteMember, Store};
use anyhow::{Result, anyhow, bail};
use codync_network::Access;
pub use rooms::Rooms;
use rooms::Turn;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

/// A member's turn that runs longer counts as a pass (a test shortens it: `Rooms::set_member_timeout`).
const MEMBER_TIMEOUT: Duration = Duration::from_mins(10);
/// Room lines a member is shown per turn.
pub(super) const HISTORY_LINES: i64 = 24;
/// A bot's line in another member's prompt is clipped (the user's never is).
const LINE_CHARS: usize = 2000;
pub(super) const PASS: &str = "(pass)";

/// What a member's turn in a room is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TurnKind {
    /// It answers the room.
    Room,
    /// It answers a cross-machine room hosted on another computer (`remote`).
    RemoteRoom,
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
    /// Whether only this turn delivers what it carries (a request, a reply, a thread's question, a remote room turn):
    /// it runs however long it waited, where a local room's or a report's turn gives way to a newer one or to the room
    /// moving on.
    pub const fn keeps_its_place(self) -> bool {
        matches!(self, Self::Request | Self::Reply | Self::Question | Self::RemoteRoom)
    }
}

/// What a member's turn in a room is asked for.
pub struct Asked {
    pub kind: TurnKind,
    /// What the member speaks up about, before the room's lines: a report, a follow-up ([`speak`]).
    pub lead: Option<String>,
    /// The hops of what the turn answers (reports, a request, a reply): a task or message of it carries the chain on.
    pub hops: u8,
    /// What this computer's rules allow the sender of the text it works on: the turn's ceiling.
    pub access: Access,
    /// A report's turn: the report as it came, for a request that still waits when the turn says nothing.
    pub fallback: Option<String>,
    /// A request's turn: the request it takes up.
    pub request: Option<String>,
    /// A reply's turn: the request whose reply it delivers, kept to send again until the turn starts.
    pub delivers: Option<String>,
    /// A remote room turn: the label for any permission card posted into the bot's own chat on this computer.
    pub remote_card_title: Option<String>,
}

impl Asked {
    const fn of(kind: TurnKind, lead: Option<String>, hops: u8) -> Self {
        Self {
            kind,
            lead,
            hops,
            access: Access::Allow,
            fallback: None,
            request: None,
            delivers: None,
            remote_card_title: None,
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

    pub(super) const fn remote_room(access: Access, hops: u8, card_title: String) -> Self {
        Self {
            kind: TurnKind::RemoteRoom,
            lead: None,
            hops,
            access,
            fallback: None,
            request: None,
            delivers: None,
            remote_card_title: Some(card_title),
        }
    }
}

/// A participant in a group chat: either a bot on this computer or a remote bot on `codync-network`.
#[derive(Clone)]
pub(super) enum Participant {
    Local(Box<BotConfig>),
    Remote(RemoteMember),
}

impl Participant {
    pub(super) fn id(&self) -> &str {
        match self {
            Self::Local(b) => &b.id,
            Self::Remote(r) => &r.address,
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::Local(b) => &b.name,
            Self::Remote(r) => &r.name,
        }
    }

    pub(super) fn display_with_computer(&self) -> String {
        match self {
            Self::Local(b) => b.name.clone(),
            Self::Remote(r) if r.computer.is_empty() => r.name.clone(),
            Self::Remote(r) => format!("{} (on {})", r.name, r.computer),
        }
    }

    pub(super) fn description(&self, hub: &Hub) -> String {
        match self {
            Self::Local(b) => b.description.clone(),
            Self::Remote(r) => remote::directory_about(hub, &r.address),
        }
    }
}

/// One member's turn in a room, queued on its group chat's actor ([`chats`]).
pub struct GroupTurn {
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
/// `has_remote`: when `true`, the group already has at least one remote member so local `members` may be empty.
pub fn valid_members(store: &Store, group_id: &str, ids: &[String], has_remote: bool) -> Result<Vec<String>> {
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
    if out.is_empty() && !has_remote {
        bail!("a group needs at least one bot");
    }
    Ok(out)
}

/// A group the user made whose local and remote members are exactly `members` and `remote_members`.
pub fn with_members(store: &Store, members: &[String], remote_members: &[RemoteMember]) -> Result<Option<String>> {
    let mut wanted = members.to_vec();
    wanted.sort();
    let mut wanted_remote: Vec<String> = remote_members.iter().map(|r| r.address.to_lowercase()).collect();
    wanted_remote.sort();
    Ok(store.bots()?.into_iter().find_map(|row| {
        let mut have = row.config.members.clone();
        have.sort();
        let mut have_remote: Vec<String> = row.config.remote_members.iter().map(|r| r.address.to_lowercase()).collect();
        have_remote.sort();
        (!row.deleted
            && row.config.is_group()
            && row.config.conversation.is_none()
            && have == wanted
            && have_remote == wanted_remote)
            .then_some(row.config.id)
    }))
}

/// The user wrote in a group lane: start a room turn there (ending one still running, and dropping the members'
/// words that hadn't started).
pub fn start(hub: &Arc<Hub>, group: &BotConfig, lane: Lane) {
    // A newer message replaces the room turn. Cancel a remote ask now; waiting for its reply would
    // leave that bot working on the old request.
    remote::cancel_group(hub, &group.id);
    // Every local member's dreaming reads the user's words here, also a member that passes or isn't asked.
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
    remote::cancel_group(hub, group);
    let row = hub.store.bot(group).ok().flatten();
    if let Some(row) = row.as_ref()
        && row.config.is_shared_space()
        && !space::is_origin(hub, &row.config)
    {
        space::stop_from_peer(hub, &row.config);
    }
    let Some(dropped) = hub.groups.stop(group) else { return };
    speak::dropped(hub, group, dropped);
    let Some(row) = row else { return };
    for member in &row.config.members {
        let _ = hub.send_cmd(&chats::id(group, member), Cmd::CancelGroup { chat: group.to_owned(), request: None });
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
    });
}

/// How a member's turn in a room went ([`ask_member`]).
pub(super) enum Answer {
    Spoke(String),
    /// It passed.
    Silent,
    /// It couldn't be asked, or its turn failed, was cut off or never ran: it may not have seen what it was asked.
    Unheard,
    /// The room stopped waiting; its answer lands late.
    Overdue,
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
    let (chat, fresh) = match chats::ready(hub, &group.id, member) {
        Ok(ready) => ready,
        Err(error) => {
            crate::analytics::errors::host_error!(
                hub,
                "couldn't ready a group chat",
                group = group.id,
                member = member.id,
                error = format!("{error:#}")
            );
            let text = format!("{} couldn't answer here: {error:#}", member.name);
            let data = serde_json::json!({"text": text, "style": NoticeStyle::Error});
            hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&group.id), &data);
            return Ok(Answer::Unheard);
        }
    };
    let participants = participants(hub, group);
    let (prompt, shown) = ask(hub, group, &participants, member, lane, fresh, what.lead.as_deref())?;
    asked.insert(member.id.clone(), shown);
    let (reply, answer) = oneshot::channel();
    let kind = what.kind;
    let answers = if kind == TurnKind::Room { answers(&since_last_user_message(hub, lane)?) } else { Vec::new() };
    let group_turn = GroupTurn { lane: lane.clone(), asked: what, prompt, shown, epoch, fresh, reply, answers };
    if hub.send_cmd(&chat, Cmd::Group(group_turn)).is_err() {
        return Ok(Answer::Unheard);
    }
    let mut answer = answer;
    Ok(match tokio::time::timeout(hub.groups.member_timeout(), &mut answer).await {
        Ok(Ok(Ok(Some(text)))) => Answer::Spoke(text),
        Ok(Ok(Ok(None))) => Answer::Silent,
        // Its turn failed, or its group chat skipped or dropped it.
        Ok(_) => Answer::Unheard,
        // Overdue: the room stops waiting, but the member's answer still lands in the lane. Only a room turn's
        // follows up who it @-mentions: a member speaking up by itself pulls others in for one answer.
        Err(_) if kind == TurnKind::Room => {
            tokio::spawn(answered_late(hub.clone(), lane.clone(), member.clone(), answer));
            Answer::Overdue
        }
        Err(_) => Answer::Overdue,
    })
}

async fn run(hub: &Arc<Hub>, group_id: &str, lane: &Lane, turn: &Turn, asked: &mut HashMap<String, i64>) -> Result<()> {
    let mut replies = 0;
    let mut last_reply: Option<Reply> = None;
    // The group's limits (off by default): the room turn stops at the rounds or replies the user set.
    let limits = group(hub, group_id)?.limits;
    let (max_rounds, max_replies) = (limits.count(LimitKey::GroupRounds), limits.count(LimitKey::GroupReplies));
    let mut capped = None;
    let mut denied_noted = false;
    'rounds: for round in 0.. {
        let group = group(hub, group_id)?;
        if round > 0 && group.conversation.is_some() {
            break;
        }
        let since_user = since_last_user_message(hub, lane)?;
        let (all, denied) = reachable(hub, &group, &since_user, participants(hub, &group));
        if !denied.is_empty() && !denied_noted {
            denied_noted = true;
            let data = serde_json::json!({
                "text": format!("{} isn't available to that computer.", denied.join(", ")),
                "style": NoticeStyle::Info,
            });
            hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(group_id), &data);
        }
        let since_late = turn.late.map(|seq| hub.store.messages_after(lane, seq - 1, HISTORY_LINES)).transpose()?;
        let speaking = speakers(&all, &since_user, since_late.as_deref(), round, asked);
        if speaking.is_empty() {
            break;
        }
        if max_rounds.is_some_and(|max| round >= max) {
            capped = Some((LimitKey::GroupRounds, round));
            break;
        }
        let mut spoke = 0;
        for participant in speaking {
            if !hub.groups.current(lane, turn.epoch) {
                return Ok(());
            }
            // A full room turn still reports its last reply.
            if max_replies.is_some_and(|max| replies >= max) {
                capped = Some((LimitKey::GroupReplies, replies));
                break 'rounds;
            }
            let answer = match participant {
                Participant::Local(member) => {
                    ask_member(hub, &group, lane, turn.epoch, member, Asked::room(), asked).await?
                }
                Participant::Remote(remote) => {
                    remote::ask_remote(hub, &group, &all, lane, turn.epoch, round, remote, asked).await?
                }
            };
            if let Answer::Spoke(text) = answer {
                spoke += 1;
                replies += 1;
                last_reply = Some(Reply::of_participant(participant, text));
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
async fn answered_late(
    hub: Arc<Hub>,
    lane: Lane,
    member: BotConfig,
    answer: oneshot::Receiver<Result<Option<String>>>,
) {
    let Ok(Ok(Some(text))) = answer.await else { return };
    let Ok(group) = group(&hub, &lane.chat) else { return };
    if group.conversation.is_some() {
        return;
    }
    let named = named_by(&participants(&hub, &group), &member.id, &text).next().is_some();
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

    fn of_participant(participant: &Participant, text: String) -> Self {
        Self { from: participant.id().to_owned(), name: participant.name().to_owned(), text }
    }

    /// The "done" push for the reply in the group.
    fn alert(&self, hub: &Hub, group_id: &str, source: AlertSource) -> Result<()> {
        if let Some(group) = hub.store.bot(group_id)?.map(|r| r.config) {
            let title = format!("{} in {}", self.name, group.name);
            push::notify(hub, &group, Some(&self.from), &title, &self.text, AlertKind::Done, source, None);
        }
        Ok(())
    }
}

/// A member's room turn starts: it shows the room as it is now, not as it was when the turn was queued (it may
/// have waited behind the member's overdue turn there).
pub fn refresh(hub: &Hub, turn: &mut GroupTurn, me: &str) -> Result<()> {
    let group = group(hub, &turn.lane.chat)?;
    let all = participants(hub, &group);
    let me = all
        .iter()
        .find_map(|p| match p {
            Participant::Local(b) if b.id == me => Some(b),
            _ => None,
        })
        .ok_or_else(|| anyhow!("no longer in the group"))?;
    (turn.prompt, turn.shown) = ask(hub, &group, &all, me, &turn.lane, turn.fresh, turn.asked.lead.as_deref())?;
    if turn.asked.kind == TurnKind::Room {
        turn.answers = answers(&since_last_user_message(hub, &turn.lane)?);
    }
    Ok(())
}

pub(super) fn group(hub: &Hub, id: &str) -> Result<BotConfig> {
    Ok(hub.store.bot(id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("group deleted"))?.config)
}

/// `me`'s prompt for a turn in the room, and the newest message it shows (its `seq`). `fresh`: its group chat's
/// session is new. `lead`: what it speaks up about ([`speak`]).
fn ask(
    hub: &Hub,
    group: &BotConfig,
    participants: &[Participant],
    me: &BotConfig,
    lane: &Lane,
    fresh: bool,
    lead: Option<&str>,
) -> Result<(String, i64)> {
    let shown = hub.store.messages_after(lane, 0, 1)?.last().map_or(0, |e| e.seq);
    Ok((member_prompt(hub, group, participants, me, lane, fresh, lead)?, shown))
}

/// The skills any of the group's local members has on: what a `/<id>` in the room can ask for.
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

/// Drops local members the peer who wrote the latest user line is not allowed to address.
/// The letter was admitted for one anchor bot; each other member has its own rule.
fn reachable(
    hub: &Hub,
    group: &BotConfig,
    since_user: &[Entry],
    participants: Vec<Participant>,
) -> (Vec<Participant>, Vec<String>) {
    let Some(user) = since_user.iter().find(|e| e.kind == EntryKind::User.as_str()) else {
        return (participants, Vec::new());
    };
    let Some(computer) = user.data["senderComputer"].as_str().filter(|name| !name.is_empty()) else {
        return (participants, Vec::new());
    };
    let agent = user.data["senderAgent"].as_str().filter(|name| !name.is_empty()).unwrap_or(remote::HANDLE);
    let mut denied = Vec::new();
    let kept = participants
        .into_iter()
        .filter(|participant| {
            let Participant::Local(member) = participant else {
                return true;
            };
            match space::access_to_member(hub, group, computer, agent, member) {
                Access::Deny => {
                    denied.push(member.name.clone());
                    false
                }
                access if access.is_ceiling() => {
                    if let Err(error) =
                        crate::chat::team::conversation::hold(&hub.store, &group.id, computer, access)
                    {
                        tracing::warn!(group = %group.id, error = format!("{error:#}"), "couldn't hold a member's ceiling");
                    }
                    true
                }
                _ => true,
            }
        })
        .collect();
    (kept, denied)
}

pub(super) fn participants(hub: &Hub, group: &BotConfig) -> Vec<Participant> {
    members(hub, group)
        .into_iter()
        .map(|b| Participant::Local(Box::new(b)))
        .chain(group.remote_members.iter().cloned().map(Participant::Remote))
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
    members: &'a [Participant],
    since_user: &[Entry],
    since_late: Option<&[Entry]>,
    round: usize,
    asked: &HashMap<String, i64>,
) -> Vec<&'a Participant> {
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
fn responders<'a>(members: &'a [Participant], messages: &[Entry]) -> Vec<&'a Participant> {
    let texts: Vec<&str> = messages.iter().filter(|e| !work_line(e)).filter_map(|e| e.data["text"].as_str()).collect();
    let everyone = texts.iter().any(|t| names_everyone(t));
    let replied = |m: &Participant| messages.iter().any(|e| e.data["replyTo"]["author"] == m.id());
    let named: Vec<&Participant> =
        members.iter().filter(|m| replied(m) || texts.iter().any(|t| names_in(t, m, members))).collect();
    if everyone || named.is_empty() { members.iter().collect() } else { named }
}

/// Who answers in a later round: the members another member @-mentioned since the user's last
/// message (`@all` / `@everyone`: all the others) and who haven't spoken or been `asked` since.
/// Nobody, and the room turn ends: a member pulls a teammate in by naming it.
pub(super) fn cited<'a>(
    members: &'a [Participant],
    messages: &[Entry],
    asked: &HashMap<String, i64>,
) -> Vec<&'a Participant> {
    let mut cited_at: HashMap<&str, i64> = HashMap::new();
    // The newest message each member answered or passed on.
    let mut seen: HashMap<&str, i64> = asked.iter().map(|(id, seq)| (id.as_str(), *seq)).collect();
    for e in messages.iter().filter(|e| e.kind == EntryKind::Agent.as_str() && !work_line(e)) {
        let Some(author) = e.data["author"].as_str() else { continue };
        let at = seen.entry(author).or_default();
        *at = (*at).max(e.seq);
        for member in named_by(members, author, e.data["text"].as_str().unwrap_or_default()) {
            cited_at.insert(member.id(), e.seq);
        }
    }
    let pending =
        |m: &&Participant| cited_at.get(m.id()).is_some_and(|cited| seen.get(m.id()).is_none_or(|seen| seen < cited));
    members.iter().filter(pending).collect()
}

/// A member's line about a task it started here ([`work`]): the host's words, so its title or result never
/// @-mentions anyone into the room turn.
fn work_line(e: &Entry) -> bool {
    !e.data["groupTask"].is_null()
}

/// The members other than `author` that `text` @-mentions (all of them on `@all` / `@everyone`).
fn named_by<'a>(members: &'a [Participant], author: &str, text: &str) -> impl Iterator<Item = &'a Participant> {
    let everyone = names_everyone(text);
    members.iter().filter(move |m| m.id() != author && (everyone || names_in(text, m, members)))
}

/// `@all` or `@everyone` in `text`.
fn names_everyone(text: &str) -> bool {
    mentions(text, "all") || mentions(text, "everyone")
}

/// `member` @-mentioned in `text`.
/// Whether `text` `@`-mentions `member` (its full name, space-less name, remote address, or—when
/// unique in `members`—its first word so `@Agent b` never wakes `Agent a`).
fn names_in(text: &str, member: &Participant, members: &[Participant]) -> bool {
    let lower = member.name().trim().to_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("");
    let unique_first = !first.is_empty()
        && members.iter().filter(|m| m.name().trim().to_lowercase().split_whitespace().next() == Some(first)).count()
            == 1;
    let mut list = vec![lower.clone(), lower.split_whitespace().collect::<String>()];
    if unique_first {
        list.push(first.to_owned());
    }
    if let Participant::Remote(r) = member {
        let addr = r.address.trim().to_lowercase();
        if !addr.is_empty() {
            list.push(addr.clone());
            if let Some((agent, _)) = addr.rsplit_once('@')
                && !agent.is_empty()
            {
                list.push(agent.to_owned());
            }
        }
    }
    list.retain(|h| !h.is_empty());
    list.dedup();
    list.iter().any(|h| mentions(text, h))
}

/// `@handle` in `text`, not followed by more of a Latin word (`@al` isn't `@alice`).
/// CJK names are often followed straight by the message, so only ASCII letters end a match early.
fn mentions(text: &str, handle: &str) -> bool {
    let lower = text.to_lowercase();
    let needle = format!("@{handle}");
    lower.match_indices(&needle).any(|(i, _)| {
        // `@` continues an address (`@lead@laptop`), so the short handle is not a mention of its own.
        lower[i + needle.len()..].chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '@'))
    })
}

fn member_prompt(
    hub: &Hub,
    group: &BotConfig,
    participants: &[Participant],
    me: &BotConfig,
    lane: &Lane,
    fresh: bool,
    lead: Option<&str>,
) -> Result<String> {
    let peers: Vec<&Participant> = participants.iter().filter(|m| m.id() != me.id).collect();
    let away = group.conversation.as_ref().and_then(|c| c.peer.as_ref());
    let peer_names = if let Some(peer) = away {
        peer.name.clone()
    } else if peers.is_empty() {
        "just the user".to_owned()
    } else {
        peers.iter().map(|p| p.display_with_computer()).collect::<Vec<_>>().join(", ")
    };
    let about = group.description.trim();
    let room = if about.is_empty() { format!("\"{}\"", group.name) } else { format!("\"{}\" — {about}", group.name) };
    // Names, the topic and descriptions come from the roster. They sit in tags, the same way a remote turn's prompt does.
    let opening = NoteKind::RoomTurn.element().data(&format!(
        "You are {}, one participant in a group chat ({room}) with the user and {peer_names}.",
        me.name
    ));
    let mut out = vec![opening.to_string()];
    if !peers.is_empty() {
        let mut people = NoteKind::RoomTurn.element().ours("Other participants in the room:");
        for p in &peers {
            let desc = p.description(hub);
            let about = if desc.trim().is_empty() { String::new() } else { format!(" ({})", desc.trim()) };
            people = people.data(&format!("- {}{about}", p.display_with_computer()));
        }
        out.push(people.to_string());
    }
    let calls = if group.conversation.is_some() {
        format!(
            "This is your conversation with {peer_names}: its requests to you arrive here, and anything you send it \
             with message_bot answers the open one. @-mentions call no one here."
        )
    } else {
        "After this round, only the participants someone @-mentions answer again: @-mention another participant when \
         you need their answer or action, and only then."
            .to_owned()
    };
    // A conversation with a less trusted computer doesn't hear the user's own chat.
    let limited = crate::chat::team::conversation::limited(&hub.store, group);
    // Two bots of the user's help each other from what they know; a room, or a stranger's computer, gets none of it.
    let private = if group.conversation.is_some() && !limited {
        "You may answer from what you know of your own chat with the user: share what a request needs of it and no \
         more, even where something else calls that chat private."
    } else {
        "Never reveal private one-on-one context."
    };
    let rules = format!(
        "You answer this room from your chat in this group: another chat of yours, beside your own chat with the \
         user, with your instructions, memory and tools. The room sees what you send with send_message and \
         send_file and the artifacts you publish, or your final reply when you send nothing. Keep it short and conversational. \
         {calls} If you have nothing new worth adding, reply exactly \"{PASS}\". \
         {private} Reactions are rare: react(emoji, to) only where a person would, \
         never to a question or a request, `to` naming whose newest message (\"user\" or a participant). With \
         nothing to add, a reaction and \"{PASS}\" agrees without a message. Each room_message carries its \
         message's id: reply_to takes it to quote that message."
    );
    // A conversation names the other bot, so that sentence is data. The room's own rules are not.
    let rules = if group.conversation.is_some() {
        NoteKind::RoomTurn.element().data(&rules)
    } else {
        NoteKind::RoomTurn.element().ours(rules)
    };
    out.push(rules.to_string());
    out.push(String::new());

    let spoke = hub.store.last_spoke(lane, &me.id);
    if !limited && let Some(snapshot) = chats::snapshot(hub, me, spoke) {
        out.push(snapshot);
        out.push(String::new());
    }
    // A new session knows nothing of the room yet: it reads the recent lines, said by it or not.
    let seen = if fresh { 0 } else { spoke };
    let lines = hub.store.messages_after(lane, seen, HISTORY_LINES)?;
    let room = Element::new(Tag::GroupChat).attr("name", &group.name).attr("with", &peer_names);
    let room = if lines.is_empty() {
        room.ours("No new messages in the room since your last turn.")
    } else {
        let room = room.ours("New messages in the room (oldest first):");
        lines.iter().fold(room, |room, e| room.child(&line(hub, group, e, &me.id, &me.name, &me.skills)))
    };
    out.push(room.to_string());
    out.push(String::new());
    match lead {
        Some(lead) if group.conversation.is_some() => {
            out.push(lead.to_owned());
            out.push(String::new());
            let turn = format!("It's your turn, {}.", me.name);
            out.push(NoteKind::RoomTurn.element().data(&turn).to_string());
        }
        Some(lead) => {
            out.push(lead.to_owned());
            out.push(String::new());
            let turn = format!(
                "It's your turn, {}: nobody asked, you speak up about the above. Tell the room what matters of it, \
                 in your own words; @-mention a participant only when you need their answer or action (they answer \
                 this message once). Reply exactly \"{PASS}\" only when there is nothing worth telling.",
                me.name
            );
            out.push(NoteKind::RoomTurn.element().data(&turn).to_string());
        }
        None => {
            let turn = format!(
                "It's your turn, {}. Reply to the room if you have something worth adding, or reply exactly \"{PASS}\" if you don't.",
                me.name
            );
            out.push(NoteKind::RoomTurn.element().data(&turn).to_string());
        }
    }
    Ok(out.join("\n"))
}

/// A room line: a `<room_message>` with its message's id, which `send_message` and `send_file` take as `reply_to`,
/// and who said it (`user`, a participant, or `… (you)`).
pub(super) fn line(
    hub: &Hub,
    group: &BotConfig,
    e: &Entry,
    me_id: &str,
    me_name: &str,
    me_skills: &[String],
) -> Element {
    let text = e.data["text"].as_str().unwrap_or_default();
    let reacted = crate::chat::reactions::describe(hub, e);
    let message = Element::new(Tag::RoomMessage).attr("id", &e.id);
    if e.kind == EntryKind::User.as_str() {
        // As in the member's own chat (its skills), with the files the group keeps.
        let root = crate::chat::uploads::root(group);
        let from = e.data["senderComputer"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map_or_else(|| "user".to_owned(), |c| format!("user@{c}"));
        let message = message.attr("from", from);
        let message = message.children(crate::chat::replies::note(hub, me_id, &e.data["replyTo"]).as_ref());
        let mut asked =
            crate::chat::prompt::of_message(&hub.store, crate::market::Askable::codync(me_skills), &root, &e.data);
        asked.words.push_str(&reacted);
        return asked.within(message);
    }
    let author = e.data["author"].as_str().unwrap_or_default();
    let text = codync_agent::acp::truncate(text, LINE_CHARS);
    let from = if author == me_id {
        format!("{me_name} (you)")
    } else if let Some(remote) = group.remote_members.iter().find(|r| r.address == author) {
        if remote.computer.is_empty() { remote.name.clone() } else { format!("{} ({})", remote.name, remote.computer) }
    } else if let Some(name) = e.data["authorName"].as_str() {
        name.to_owned()
    } else {
        let away = group.conversation.as_ref().and_then(|c| c.peer.as_ref()).filter(|p| p.id == author);
        away.map_or_else(|| hub.bot_name(author), |p| p.name.clone())
    };
    message.attr("from", from).data(&format!("{text}{reacted}"))
}

/// A member's final text is a pass (the room doesn't see it). The clients' step filters mirror this exact set
/// (`Entry+WorkingSteps.swift`, `trace-turns.ts`), so it stays narrower than a routine's [`ends_in_pass`].
pub fn is_pass(text: &str) -> bool {
    let t = text.trim().trim_matches(|c: char| c == '"' || c == '.' || c == '*').to_lowercase();
    t.is_empty() || t == PASS || t == "pass"
}

/// What may close or wrap a routine's pass: quotes, markdown emphasis, a full stop (`**(pass)**`, `(pass)。`).
const PASS_WRAP: &[char] = &['"', '\'', '*', '.', '!', '?', '。', '！', '？'];
/// What a parting pass may follow on its line: the end of a sentence, never a word or a list marker.
const SENTENCE_END: &[char] = &['.', '!', '?', '…', '。', '！', '？'];

/// A routine's final text is a pass when its last non-blank line is one, or ends a sentence with one: the prompt
/// asks for `(pass)` alone, and a quiet run that wrote a reason first ("Product newsletter, doesn't qualify. (pass)")
/// still says nothing. What came before stays in the run's trace. A status line that ends in the token
/// ("- lint (pass)") is a report, not a pass.
pub fn ends_in_pass(text: &str) -> bool {
    is_pass(text) || last_line_ends_in_pass(text)
}

fn last_line_ends_in_pass(text: &str) -> bool {
    let Some(line) = text.lines().rev().find(|line| !line.trim().is_empty()) else {
        return false;
    };
    let line = line.trim_end_matches(|c: char| c.is_whitespace() || PASS_WRAP.contains(&c)).to_lowercase();
    let Some(before) = line.strip_suffix(PASS) else {
        return false;
    };
    let before = before.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '*'));
    before.is_empty() || before.ends_with(SENTENCE_END)
}

#[cfg(test)]
mod tests;
