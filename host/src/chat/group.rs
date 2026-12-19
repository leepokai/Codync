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
use crate::remote::push::{self, AlertKind, AlertSource};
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
    /// A report's turn: the report as it came, for a request that still waits when the turn says nothing.
    pub fallback: Option<String>,
    /// A request's turn: the request it takes up.
    pub request: Option<String>,
    /// A reply's turn: the request whose reply it delivers, kept to send again until the turn starts.
    pub delivers: Option<String>,
}

impl Asked {
    const fn of(kind: TurnKind, lead: Option<String>, hops: u8) -> Self {
        Self { kind, lead, hops, hold: Hold::FREE, fallback: None, request: None, delivers: None }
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
    pub lane: Lane,
    pub asked: Asked,
    pub prompt: String,
    /// The newest message `prompt` shows (its `seq`): a reaction goes on what the member saw.
    pub shown: i64,
    /// The room turn that asked; a member skips it once a newer one started (see [`Rooms::current`]).
    pub epoch: u64,
    /// The member's own flight generation (`0` for non-pooled turns); targeted admin steer bumps only
    /// the admin's generation so other members continue uninterrupted.
    pub member_gen: u64,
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

/// Returns `true` when an incoming user message in `group` must wait in the queue instead of dispatching
/// immediately (all concurrency slots busy, or all target members currently in flight).
pub fn should_queue_message(hub: &Hub, group: &BotConfig, data: &serde_json::Value) -> bool {
    if group.conversation.is_some() || !hub.groups.is_running(&group.id) {
        return false;
    }
    let synthetic = Entry {
        id: String::new(),
        seq: 0,
        bot_id: group.id.clone(),
        rev: 0,
        kind: EntryKind::User.as_str().to_owned(),
        turn: 0,
        data: data.clone(),
        created_at: 0,
        updated_at: 0,
    };
    let members = members(hub, group);
    let targets: Vec<String> = responders(&members, &[synthetic]).into_iter().map(|m| m.id.clone()).collect();
    hub.groups.should_queue(&group.id, &targets, hub.groups.room_concurrency())
}

/// Resolves who `steer()` interrupts and dispatches to:
/// 1. Group's `lead` bot
/// 2. The single explicitly named member (when exactly one member is `@`-mentioned / replied to)
/// 3. First member in the group
fn resolve_steer_targets(members: &[BotConfig], entry: &Entry) -> Vec<String> {
    if let Some(lead) = members.iter().find(|m| m.lead) {
        return vec![lead.id.clone()];
    }
    let named = explicit_targets(members, std::slice::from_ref(entry));
    if named.len() == 1 {
        return vec![named[0].id.clone()];
    }
    members.first().map(|m| vec![m.id.clone()]).unwrap_or_default()
}

/// Enqueues a saved `status: "queued"` user entry into the group's slot-pool waiting list.
pub fn enqueue_user(hub: &Hub, group: &BotConfig, entry: &Entry) {
    let members = members(hub, group);
    let targets: Vec<String> =
        responders(&members, std::slice::from_ref(entry)).into_iter().map(|m| m.id.clone()).collect();
    hub.groups.enqueue_user(&group.id, &entry.id, targets);
}

/// Dispatches an already-`sent` user message directly into the group's slot pool without interrupting peers.
pub fn dispatch_sent(hub: &Arc<Hub>, group: &BotConfig, lane: Lane, entry_id: &str) {
    // Every member's dreaming reads the user's words here, also a member that passes or isn't asked.
    for member in &group.members {
        let _ = hub.send_cmd(member, Cmd::DreamRecount);
    }
    let conversation = group.conversation.is_some();
    if conversation {
        crate::analytics::capture(hub, crate::analytics::Event::ConversationMessaged, serde_json::Map::new());
    }
    let Some(entry) = hub.store.entry(entry_id) else {
        start(hub, group, lane);
        return;
    };
    let members = members(hub, group);
    let targets: Vec<String> =
        responders(&members, std::slice::from_ref(&entry)).into_iter().map(|m| m.id.clone()).collect();
    let (turn, dropped) = hub.groups.dispatch_asks(&lane, &targets, conversation);
    speak::dropped(hub, &group.id, dropped);
    if let Some(turn) = turn {
        spawn_pool(hub, group.id.clone(), lane, turn);
    }
}

/// The user wrote in a group lane: dispatch into the slot pool (ending unstarted member words in non-conversations).
pub fn start(hub: &Arc<Hub>, group: &BotConfig, lane: Lane) {
    if let Ok(since_user) = since_last_user_message(hub, &lane)
        && let Some(entry) = since_user.first().filter(|e| e.kind == EntryKind::User.as_str())
    {
        dispatch_sent(hub, group, lane, &entry.id);
        return;
    }
    for member in &group.members {
        let _ = hub.send_cmd(member, Cmd::DreamRecount);
    }
    let conversation = group.conversation.is_some();
    if conversation {
        crate::analytics::capture(hub, crate::analytics::Event::ConversationMessaged, serde_json::Map::new());
    }
    let members = members(hub, group);
    let since_user = since_last_user_message(hub, &lane).unwrap_or_default();
    let targets: Vec<String> = responders(&members, &since_user).into_iter().map(|m| m.id.clone()).collect();
    let (turn, dropped) = hub.groups.dispatch_asks(&lane, &targets, conversation);
    speak::dropped(hub, &group.id, dropped);
    if let Some(turn) = turn {
        spawn_pool(hub, group.id.clone(), lane, turn);
    }
}

/// Targeted admin steer: interrupts ONLY the resolved admin (lead -> single named member -> first member)
/// while leaving all other members' replies running untouched.
pub fn steer(hub: &Arc<Hub>, group: &BotConfig, entry_id: &str) -> Result<()> {
    let lane = Lane::main(&group.id);
    let entry = hub.store.entry(entry_id).ok_or_else(|| anyhow!("that message isn't waiting any more"))?;
    let members = members(hub, group);
    let targets = resolve_steer_targets(&members, &entry);
    let Some((turn, dropped)) =
        hub.groups.steer_entry_targeted(&lane, entry_id, &targets, group.conversation.is_some())
    else {
        bail!("that message isn't waiting any more");
    };
    speak::dropped(hub, &group.id, dropped);
    if let Some(mut e) = hub.store.entry(entry_id) {
        e.data["status"] = "sent".into();
        hub.set_entry(entry_id, &e.data);
    }
    for member in &targets {
        let _ = hub.send_cmd(&chats::id(&group.id, member), Cmd::CancelGroup { chat: group.id.clone() });
    }
    hub.emit_bot(&group.id);
    for member in &group.members {
        let _ = hub.send_cmd(member, Cmd::DreamRecount);
    }
    if let Some(turn) = turn {
        spawn_pool(hub, group.id.clone(), lane, turn);
    }
    Ok(())
}

/// Removes a queued user message without disrupting any running member turns.
pub fn unqueue(hub: &Hub, group: &BotConfig, entry_id: &str) -> Result<()> {
    if !hub.groups.unqueue_entry(&group.id, entry_id) {
        bail!("that message isn't waiting any more");
    }
    if let Some(mut e) = hub.store.entry(entry_id) {
        e.data["status"] = "cancelled".into();
        e.data["removed"] = true.into();
        hub.set_entry(entry_id, &e.data);
        hub.emit_bot(&group.id);
    }
    Ok(())
}

/// Brings a queued group user message back to the composer (`recallQueued`).
pub fn recall_queued(
    hub: &Hub,
    group: &BotConfig,
    entry_id: &str,
    ask: crate::agent::bot::RecallAsk,
) -> Result<crate::agent::bot::Recalled, crate::agent::bot::RecallRefused> {
    use crate::agent::bot::{RecallRefused, Recalled};
    use crate::analytics::Recall;
    if !hub.groups.unqueue_entry(&group.id, entry_id) {
        let sent = hub.store.entry(entry_id).is_some_and(|e| {
            e.data["removed"] != true && matches!(e.data["status"].as_str(), None | Some("sent" | "completed"))
        });
        let err = if sent { RecallRefused::Sent } else { RecallRefused::Gone };
        crate::analytics::queued_message_recalled(
            hub,
            if err == RecallRefused::Sent { Recall::TooLate } else { Recall::Failed },
            0,
            false,
            ask,
        );
        return Err(err);
    }
    let Some(mut e) = hub.store.entry(entry_id) else {
        crate::analytics::queued_message_recalled(hub, Recall::Failed, 0, false, ask);
        return Err(RecallRefused::Gone);
    };
    e.data["status"] = "cancelled".into();
    e.data["removed"] = true.into();
    hub.set_entry(entry_id, &e.data);
    hub.emit_bot(&group.id);
    let recalled = Recalled::of(&e.data);
    let files = recalled.attachments.as_array().map_or(0, Vec::len);
    crate::analytics::queued_message_recalled(hub, Recall::Recalled, files, false, ask);
    Ok(recalled)
}

/// Stop in `group`: ends its room turn, cancels queued user messages, and drops the members' words
/// that hadn't started. In a conversation it cancels the requests there too.
pub fn stop(hub: &Hub, group: &str) {
    crate::chat::team::conversation::cancel(hub, group);
    let Some((drained, dropped)) = hub.groups.stop_and_drain(group) else { return };
    speak::dropped(hub, group, dropped);
    for entry_id in drained {
        if let Some(mut e) = hub.store.entry(&entry_id) {
            e.data["status"] = "cancelled".into();
            hub.set_entry(&entry_id, &e.data);
        }
    }
    let Ok(Some(row)) = hub.store.bot(group) else { return };
    for member in &row.config.members {
        let _ = hub.send_cmd(&chats::id(group, member), Cmd::CancelGroup { chat: group.to_owned() });
    }
    hub.emit_bot(group);
}

/// Runs a slot-pool room turn: dispatches members concurrently up to `room_concurrency`, immediately
/// backfills freed slots from queued user messages, and wakes on `Notify` when a direct `@idle`
/// message or targeted admin steer arrives.
fn spawn_pool(hub: &Arc<Hub>, group_id: String, lane: Lane, turn: Turn) {
    let hub = hub.clone();
    tokio::spawn(async move {
        let mut asked: HashMap<String, i64> = HashMap::new();
        let mut next = Some(turn);
        while let Some(mut t) = next {
            let ran = match t.speak.take() {
                Some(words) => speak::run(&hub, &group_id, &lane, t.epoch, words, &mut asked).await,
                None if t.late.is_some() || group(&hub, &group_id).is_ok_and(|g| g.conversation.is_some()) => {
                    run(&hub, &group_id, &lane, &t, &mut asked).await
                }
                None => {
                    return run_pooled(&hub, &group_id, &lane, t.epoch, &mut asked).await.unwrap_or_else(|error| {
                        tracing::warn!(group = %group_id, error = format!("{error:#}"), "pooled room turn failed");
                    });
                }
            };
            if let Err(error) = ran {
                tracing::warn!(group = %group_id, error = format!("{error:#}"), "room turn failed");
            }
            next = hub.groups.ended(&lane, t.epoch);
        }
    });
}

async fn run_pooled(
    hub: &Arc<Hub>,
    group_id: &str,
    lane: &Lane,
    epoch: u64,
    asked: &mut HashMap<String, i64>,
) -> Result<()> {
    let notify = hub.groups.notify_handle(lane);
    let mut join_set: tokio::task::JoinSet<(String, u64, usize, i64, Result<Answer>)> = tokio::task::JoinSet::new();
    let mut replies = 0usize;
    let mut last_reply: Option<Reply> = None;
    let mut capped = None;

    loop {
        let group_cfg = group(hub, group_id)?;
        let limit = if group_cfg.conversation.is_some() { 1 } else { hub.groups.room_concurrency() };
        let (max_rounds, max_replies) =
            (group_cfg.limits.count(LimitKey::GroupRounds), group_cfg.limits.count(LimitKey::GroupReplies));

        while let Some(taken) = hub.groups.take_next_ask(lane, epoch, limit) {
            if let Some(entry_id) = taken.promoted_entry
                && let Some(mut e) = hub.store.entry(&entry_id)
                && e.data["status"] == "queued"
            {
                e.data["status"] = "sent".into();
                hub.set_entry(&entry_id, &e.data);
                hub.emit_bot(group_id);
            }
            if max_rounds.is_some_and(|max| taken.ask.round >= max) {
                capped = Some((LimitKey::GroupRounds, taken.ask.round));
                hub.groups.finish_member_flight(lane, &taken.ask.member, taken.ask.flight_gen);
                continue;
            }
            if max_replies.is_some_and(|max| replies >= max) {
                capped = Some((LimitKey::GroupReplies, replies));
                hub.groups.finish_member_flight(lane, &taken.ask.member, taken.ask.flight_gen);
                continue;
            }
            let members_list = members(hub, &group_cfg);
            let Some(member) = members_list.into_iter().find(|m| m.id == taken.ask.member) else {
                hub.groups.finish_member_flight(lane, &taken.ask.member, taken.ask.flight_gen);
                continue;
            };
            let member_id = member.id.clone();
            let member_gen = taken.ask.flight_gen;
            let round = taken.ask.round;
            let hub_clone = hub.clone();
            let group_clone = group_cfg.clone();
            let lane_clone = lane.clone();
            let asked_snapshot = asked.clone();
            join_set.spawn(async move {
                let mut local_asked = asked_snapshot;
                let res = ask_member_with_gen(
                    &hub_clone,
                    &group_clone,
                    &lane_clone,
                    TurnGen { epoch, member_gen },
                    &member,
                    Asked::room(),
                    &mut local_asked,
                )
                .await;
                let shown = local_asked.get(&member_id).copied().unwrap_or(0);
                (member_id, member_gen, round, shown, res)
            });
        }

        if join_set.is_empty() {
            if let Some(Ok(next_turn)) = hub.groups.try_finish_pool(lane, epoch) {
                if let Some((limit_key, at)) = capped {
                    limited(hub, group_id, lane, limit_key, at);
                }
                if let Some(reply) = last_reply {
                    let _ = reply.alert(hub, group_id, AlertSource::Reply);
                }
                if let Some(next_turn) = next_turn {
                    spawn_pool(hub, group_id.to_owned(), lane.clone(), next_turn);
                }
                return Ok(());
            }
            notify.notified().await;
            continue;
        }

        tokio::select! {
            Some(joined) = join_set.join_next() => {
                if let Ok((member_id, member_gen, round, shown, res)) = joined {
                    hub.groups.finish_member_flight(lane, &member_id, member_gen);
                    if !hub.groups.is_member_current(lane, epoch, &member_id, member_gen) {
                        continue;
                    }
                    match res {
                        Ok(Answer::Spoke(text)) => {
                            replies += 1;
                            let name = hub.bot_name(&member_id);
                            last_reply = Some(Reply { from: member_id.clone(), name, text });
                            let seq = hub.store.last_spoke(lane, &member_id).max(shown);
                            asked.entry(member_id.clone()).and_modify(|s| *s = (*s).max(seq)).or_insert(seq);
                            if let Ok(g) = group(hub, group_id)
                                && g.conversation.is_none()
                                && let Ok(since_user) = since_last_user_message(hub, lane)
                            {
                                let all_members = members(hub, &g);
                                let next_cited: Vec<String> = cited(&all_members, &since_user, asked)
                                    .into_iter()
                                    .map(|m| m.id.clone())
                                    .collect();
                                if !next_cited.is_empty() {
                                    hub.groups.enqueue_round_asks(lane, epoch, round + 1, &next_cited);
                                }
                            }
                        }
                        Ok(Answer::Silent) => {
                            asked.entry(member_id).and_modify(|s| *s = (*s).max(shown)).or_insert(shown);
                        }
                        Ok(Answer::Unheard | Answer::Overdue) | Err(_) => {}
                    }
                }
            }
            () = notify.notified() => {}
        }
    }
}

/// Runs `turn` in the background, then the room turns that follow it ([`Rooms::ended`]).
fn spawn(hub: &Arc<Hub>, group_id: String, lane: Lane, turn: Turn) {
    spawn_pool(hub, group_id, lane, turn);
}

/// How a member's turn in a room went ([`ask_member`]).
enum Answer {
    Spoke(String),
    /// It passed.
    Silent,
    /// It couldn't be asked, or its turn failed, was cut off or never ran: it may not have seen what it was asked.
    Unheard,
    /// The room stopped waiting; its answer lands late.
    Overdue,
}

#[derive(Clone, Copy)]
struct TurnGen {
    epoch: u64,
    member_gen: u64,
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
    ask_member_with_gen(hub, group, lane, TurnGen { epoch, member_gen: 0 }, member, what, asked).await
}

async fn ask_member_with_gen(
    hub: &Arc<Hub>,
    group: &BotConfig,
    lane: &Lane,
    turn: TurnGen,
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
    let (prompt, shown) = ask(hub, group, &members, member, lane, (fresh, what.hold), what.lead.as_deref())?;
    asked.insert(member.id.clone(), shown);
    let (reply, answer) = oneshot::channel();
    let kind = what.kind;
    let answers = if kind == TurnKind::Room { answers(&since_last_user_message(hub, lane)?) } else { Vec::new() };
    let group_turn = GroupTurn {
        lane: lane.clone(),
        asked: what,
        prompt,
        shown,
        epoch: turn.epoch,
        member_gen: turn.member_gen,
        fresh,
        reply,
        answers,
    };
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
            if let Answer::Spoke(text) = ask_member(hub, &group, lane, turn.epoch, member, Asked::room(), asked).await?
            {
                spoke += 1;
                replies += 1;
                last_reply = Some(Reply::of(member, text));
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
    let members = members(hub, &group);
    let me = members.iter().find(|m| m.id == me).ok_or_else(|| anyhow!("no longer in the group"))?;
    (turn.prompt, turn.shown) =
        ask(hub, &group, &members, me, &turn.lane, (turn.fresh, turn.asked.hold), turn.asked.lead.as_deref())?;
    if turn.asked.kind == TurnKind::Room {
        turn.answers = answers(&since_last_user_message(hub, &turn.lane)?);
    }
    Ok(())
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
) -> Result<(String, i64)> {
    let shown = hub.store.messages_after(lane, 0, 1)?.last().map_or(0, |e| e.seq);
    Ok((member_prompt(hub, group, members, me, lane, (fresh, hold), lead)?, shown))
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

/// Explicit `@mention` or `replyTo` targets in `messages` (ignoring `@all` / `@everyone`).
fn explicit_targets<'a>(members: &'a [BotConfig], messages: &[Entry]) -> Vec<&'a BotConfig> {
    let texts: Vec<&str> = messages.iter().filter(|e| !work_line(e)).filter_map(|e| e.data["text"].as_str()).collect();
    let replied = |m: &BotConfig| messages.iter().any(|e| e.data["replyTo"]["author"] == m.id.as_str());
    members.iter().filter(|m| replied(m) || texts.iter().any(|t| names(t, m))).collect()
}

/// Who answers the user: the members @-mentioned or replied to since the user's last message, or
/// everyone when nobody (or `@all` / `@everyone`) is.
fn responders<'a>(members: &'a [BotConfig], messages: &[Entry]) -> Vec<&'a BotConfig> {
    let texts: Vec<&str> = messages.iter().filter(|e| !work_line(e)).filter_map(|e| e.data["text"].as_str()).collect();
    let everyone = texts.iter().any(|t| names_everyone(t));
    let named = explicit_targets(members, messages);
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

fn member_prompt(
    hub: &Hub,
    group: &BotConfig,
    members: &[BotConfig],
    me: &BotConfig,
    lane: &Lane,
    (fresh, hold): (bool, Hold),
    lead: Option<&str>,
) -> Result<String> {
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
             with message_bot answers the open one. @-mentions call no one here."
        )
    } else {
        "After this round, only the participants someone @-mentions answer again: @-mention another participant when \
         you need their answer or action, and only then."
            .to_owned()
    };
    // A conversation with a less trusted computer doesn't hear the user's own chat, nor does a turn on words from
    // elsewhere that came in where it is (an answer to a request this bot sent on from here).
    let limited = hold.away || crate::chat::team::conversation::limited(&hub.store, group);
    // Two bots of the user's help each other from what they know; a room, or a stranger's computer, gets none of it.
    let private = if group.conversation.is_some() && !limited {
        "You may answer from what you know of your own chat with the user: share what a request needs of it and no \
         more, even where something else calls that chat private."
    } else {
        "Never reveal private one-on-one context."
    };
    out.push(format!(
        "You answer this room from your chat in this group: another chat of yours, beside your own chat with the \
         user, with your instructions, memory and tools. The room sees what you send with send_message and \
         send_file and the artifacts you publish, or your final reply when you send nothing. Keep it short and conversational. \
         {calls} If you have nothing new worth adding, reply exactly \"{PASS}\". \
         {private} Reactions are rare: react(emoji, to) only where a person would, \
         never to a question or a request, `to` naming whose newest message (\"user\" or a participant). With \
         nothing to add, a reaction and \"{PASS}\" agrees without a message. Each room_message carries its \
         message's id: reply_to takes it to quote that message."
    ));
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
        let withheld = lines.iter().filter(|e| !covers(hold, e)).count();
        if withheld > 0 {
            let properties = serde_json::json!({"count": withheld, "conversation": group.conversation.is_some()});
            let properties = properties.as_object().cloned().unwrap_or_default();
            crate::analytics::capture(hub, crate::analytics::Event::RoomWordsWithheld, properties);
        }
        let room = room.ours("New messages in the room (oldest first):");
        lines.iter().fold(room, |room, e| room.child(&line(hub, group, e, me, hold)))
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
    Ok(out.join("\n"))
}

/// What a turn reads of a room message held further than it: that it is there, never its words, which wait for a turn
/// held as strictly.
const WITHHELD: &str = "(A message held to a lower level by the user's access rules: it gets a turn of its own.)";

/// Whether a turn held by `hold` may read the words of room message `e`: held as strictly, and kept from messaging on
/// where they came from elsewhere.
fn covers(hold: Hold, e: &Entry) -> bool {
    use crate::chat::team::conversation::{from_elsewhere, held};
    let access = hold.access();
    crate::access::stricter(held(&e.data), access) == access && (hold.away || !from_elsewhere(&e.data))
}

/// What the user's message `e` quotes (`replyTo`), as a turn held by `hold` reads it: of a message held further,
/// that it is there ([`WITHHELD`]).
fn quoted(hub: &Hub, e: &Entry, hold: Hold) -> serde_json::Value {
    let quote = &e.data["replyTo"];
    match quote["id"].as_str().and_then(|id| hub.store.entry(id)).filter(|of| !covers(hold, of)) {
        Some(of) => crate::chat::replies::quote_of(&of.id, quote["author"].as_str().unwrap_or_default(), WITHHELD),
        None => quote.clone(),
    }
}

/// A room line: a `<room_message>` with its message's id, which `send_message` and `send_file` take as `reply_to`,
/// and who said it (`user`, a participant, or `… (you)`); words `hold` doesn't cover show as [`WITHHELD`].
fn line(hub: &Hub, group: &BotConfig, e: &Entry, me: &BotConfig, hold: Hold) -> Element {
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
    let text = codync_agent::acp::truncate(text, LINE_CHARS);
    let from = if author == me.id {
        format!("{} (you)", me.name)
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
