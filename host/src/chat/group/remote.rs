//! Cross-machine group chats over `codync-network`.
//!
//! A group chat lives on the computer where the user created it (the room host). When a room turn asks a remote
//! member (`BotConfig::remote_members`), the room host sends a `codync-network` letter with `meta.codyncGroup` to that
//! member's computer. The receiving computer runs the bot in a hidden side row (`groupchat-rgroup-…`) held to its own
//! access-rule ceiling, routes any approval cards to that bot's own chat on its own computer, and sends the reply (or
//! `(pass)` / failure) back in a reply letter.

use super::{Answer, Asked, GroupTurn, HISTORY_LINES, PASS, Participant, chats, line};
use crate::LockExt;
use crate::agent::bot::{Cmd, NoticeStyle};
use crate::analytics::{self, Event, NetworkStage};
use crate::hub::{BotStatus, Hub, Runtime};
use crate::network::{Recipient, Target};
use crate::prompt::{Element, NoteKind, Tag};
use crate::store::{BotConfig, EntryKind, Lane, RemoteMember, now_ms};
use anyhow::{Result, bail};
use codync_network::{Access, Address, Letter, Message, Sent};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

/// Reserved network sender address for cross-machine group rooms.
pub const HANDLE: &str = "codync-group";

/// Prefix for synthetic group IDs on a remote computer answering a room hosted elsewhere.
pub const REMOTE_GROUP_PREFIX: &str = "rgroup-";

/// How a remote computer replied to a room turn.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum ReplyStatus {
    Replied,
    Pass,
    Failed,
    Cancelled,
}

/// Wire payload carried in `Letter.meta["codyncGroup"]`.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum GroupMeta {
    Turn {
        #[serde(rename = "groupId")]
        group_id: String,
        #[serde(rename = "groupName")]
        group_name: String,
        #[serde(rename = "groupAbout", default)]
        group_about: String,
    },
    Reply {
        status: ReplyStatus,
    },
    Cancel {
        #[serde(rename = "turnId")]
        turn_id: String,
    },
}

struct PendingTurn {
    group_id: String,
    target: Target,
    reply: oneshot::Sender<RemoteReply>,
}

struct RemoteReply {
    body: String,
    status: ReplyStatus,
    access: Access,
}

/// Outbound and inbound state for cross-machine group turns on this host.
#[derive(Default)]
pub struct RemoteGroups {
    /// Outbound remote room turns waiting on a peer computer, keyed by letter id.
    pending: Mutex<HashMap<String, PendingTurn>>,
    /// Live runtime status per group while waiting on a remote member.
    working: Mutex<HashMap<String, Runtime>>,
    /// Active inbound remote room turns on this computer: request letter id → side-row chat id.
    inbound: Mutex<HashMap<String, String>>,
    /// Working state the origin announced, so this computer can show Stop while the room runs elsewhere.
    shared: Mutex<HashMap<String, Runtime>>,
    /// Last activity snapshot announced to peers, so an unchanged room is not sent again.
    announced: Mutex<HashMap<String, String>>,
    /// Inbound room turns running on this computer, keyed by the space id: how many, and when the first began.
    inbound_rooms: Mutex<HashMap<String, (usize, i64)>>,
}

impl RemoteGroups {
    /// Whether `group_id` is currently waiting on a remote member.
    pub fn runtime(&self, group_id: &str) -> Option<Runtime> {
        self.working.locked().get(group_id).cloned()
    }

    fn set_working(&self, hub: &Hub, group_id: &str, activity: String) {
        let rt = Runtime {
            status: BotStatus::Working,
            activity,
            started_at: Some(now_ms()),
            lane: Some(Lane::main(group_id)),
            ..Runtime::default()
        };
        self.working.locked().insert(group_id.to_owned(), rt);
        hub.emit_bot(group_id);
    }

    fn clear_working(&self, hub: &Hub, group_id: &str) {
        if self.working.locked().remove(group_id).is_some() {
            hub.emit_bot(group_id);
        }
    }

    /// The room state a peer was told, when this computer is not the one running the turn.
    pub fn shared(&self, group_id: &str) -> Option<Runtime> {
        self.shared.locked().get(group_id).cloned()
    }

    /// Remembers the origin's room state and tells clients when it changed.
    pub fn set_shared(&self, hub: &Hub, group_id: &str, status: BotStatus, activity: String, started_at: Option<i64>) {
        let rt = Runtime { status, activity, started_at, lane: Some(Lane::main(group_id)), ..Runtime::default() };
        let changed = {
            let mut map = self.shared.locked();
            let same = map.get(group_id).is_some_and(|old| {
                old.status == rt.status && old.activity == rt.activity && old.started_at == rt.started_at
            });
            if same {
                false
            } else {
                map.insert(group_id.to_owned(), rt);
                true
            }
        };
        if changed {
            hub.emit_bot(group_id);
        }
    }

    pub fn clear_shared(&self, hub: &Hub, group_id: &str) {
        if self.shared.locked().remove(group_id).is_some() {
            hub.emit_bot(group_id);
        }
    }

    /// The space on this computer is busy with an inbound turn, even though that turn uses a side-row chat.
    pub fn inbound_room(&self, group_id: &str) -> Option<i64> {
        self.inbound_rooms.locked().get(group_id).filter(|(n, _)| *n > 0).map(|(_, at)| *at)
    }

    /// Marks `group_id` busy while an inbound turn runs here. The first one is what clients see.
    pub fn begin_inbound_room(&self, hub: &Hub, group_id: &str) {
        let known =
            hub.store.bot(group_id).ok().flatten().is_some_and(|row| !row.deleted && row.config.is_shared_space());
        if !known {
            return;
        }
        let show = {
            let mut rooms = self.inbound_rooms.locked();
            let entry = rooms.entry(group_id.to_owned()).or_insert((0, now_ms()));
            entry.0 += 1;
            entry.0 == 1
        };
        if show {
            hub.emit_bot(group_id);
        }
    }

    /// One inbound turn for `group_id` ended. The room goes idle when none remain.
    pub fn end_inbound_room(&self, hub: &Hub, group_id: &str) {
        let hide = {
            let mut rooms = self.inbound_rooms.locked();
            let Some(entry) = rooms.get_mut(group_id) else { return };
            entry.0 = entry.0.saturating_sub(1);
            if entry.0 == 0 {
                rooms.remove(group_id);
                true
            } else {
                false
            }
        };
        if hide {
            hub.emit_bot(group_id);
        }
    }

    /// `true` the first time `snapshot` is seen for `group_id`.
    pub fn note_announced(&self, group_id: &str, snapshot: &str) -> bool {
        let mut map = self.announced.locked();
        if map.get(group_id).is_some_and(|old| old == snapshot) {
            return false;
        }
        map.insert(group_id.to_owned(), snapshot.to_owned());
        true
    }
}

/// Fits `text` in one letter body. [`codync_agent::acp::truncate`] keeps `max` bytes and then adds
/// `…`, which the wire refuses.
fn fit_body(text: &str, keep_tail: bool) -> String {
    const MARK: &str = "…";
    let max = codync_network::MAX_BODY;
    if text.len() <= max {
        return text.to_owned();
    }
    if !keep_tail {
        let mut end = max.saturating_sub(MARK.len());
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        return format!("{}{MARK}", &text[..end]);
    }
    let tail_budget = 240.min(max.saturating_sub(MARK.len()));
    let mut tail_start = text.len().saturating_sub(tail_budget);
    while tail_start < text.len() && !text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    let tail = &text[tail_start..];
    let mut head_end = max.saturating_sub(MARK.len() + tail.len());
    while head_end > 0 && !text.is_char_boundary(head_end) {
        head_end -= 1;
    }
    if head_end >= tail_start {
        return format!("{}{MARK}", &text[..head_end.min(text.len())]);
    }
    format!("{}{MARK}{tail}", &text[..head_end])
}

/// Validates and normalizes a group's `remoteMembers` against this computer's networks.
/// Keeps already-saved entries when their peer computer is temporarily unreachable.
pub fn valid_remote_members(
    hub: &Hub,
    requested: &[RemoteMember],
    existing: &[RemoteMember],
    space_network: &str,
) -> Result<Vec<RemoteMember>> {
    let mut out: Vec<RemoteMember> = Vec::new();
    let mut network_id: Option<String> = None;
    for item in requested {
        let raw = item.address.trim();
        if raw.is_empty() {
            continue;
        }
        let resolved = match hub.network.recipient(raw) {
            Ok(Recipient::There(target)) => {
                if !same_network(hub, space_network, &target.network) {
                    bail!("a shared space can only include bots from one network");
                }
                if let Some(network) = &network_id {
                    if !target.network.eq_ignore_ascii_case(network) {
                        bail!("a shared space can only include bots from one network");
                    }
                } else {
                    network_id = Some(target.network.clone());
                }
                let canonical = hub.network.address_text(&target);
                let (dir_name, dir_computer) = directory_info(hub, &target);
                let name = dir_name
                    .or_else(|| (!item.name.trim().is_empty()).then(|| item.name.trim().to_owned()))
                    .unwrap_or_else(|| target.address.agent.clone());
                let computer = dir_computer.unwrap_or_else(|| target.address.computer.clone());
                let (avatar_color, avatar_shape) = RemoteMember::avatar_for(&canonical);
                RemoteMember { address: canonical, name, computer, avatar_color, avatar_shape }
            }
            Ok(Recipient::Here(_)) => {
                bail!("{raw} is a bot on this computer; add it as a local member instead");
            }
            Err(error) => {
                if let Some(kept) = existing.iter().find(|e| e.address.eq_ignore_ascii_case(raw)) {
                    if let Some(named) = network_in_address(&kept.address).or_else(|| network_in_address(raw)) {
                        let against = network_id.as_deref().unwrap_or(space_network);
                        if !same_network(hub, against, named) {
                            bail!("a shared space can only include bots from one network");
                        }
                    }
                    kept.clone()
                } else {
                    return Err(error);
                }
            }
        };
        if !out.iter().any(|o| o.address.eq_ignore_ascii_case(&resolved.address)) {
            out.push(resolved);
        }
    }
    Ok(out)
}

/// Looks up a remote agent's current display name, computer name and description from the network directory.
pub(super) fn directory_about(hub: &Hub, address: &str) -> String {
    let Ok(Recipient::There(target)) = hub.network.recipient(address) else { return String::new() };
    hub.network
        .slot(Some(&target.network))
        .ok()
        .and_then(|slot| {
            slot.node
                .directory()
                .into_iter()
                .find(|p| p.name == target.address.computer)
                .and_then(|p| p.agents.into_iter().find(|a| a.id == target.address.agent))
                .map(|a| a.about)
        })
        .unwrap_or_default()
}

/// The network named in `agent@computer.network`, if the address has one.
fn network_in_address(address: &str) -> Option<&str> {
    let (_, rest) = address.rsplit_once('@')?;
    crate::network::split_computer(rest).1
}

/// `expected` and `named` are the same network: either string may be a slot id, a network id, or a slot name.
fn same_network(hub: &Hub, expected: &str, named: &str) -> bool {
    if expected.is_empty() || named.is_empty() || expected.eq_ignore_ascii_case(named) {
        return true;
    }
    let matches = |slot: &crate::network::Slot, other: &str| {
        slot.id == other || slot.name.eq_ignore_ascii_case(other) || slot.node.network_id().as_deref() == Some(other)
    };
    hub.network.slot(Some(expected)).is_ok_and(|slot| matches(&slot, named))
        || hub.network.slot(Some(named)).is_ok_and(|slot| matches(&slot, expected))
}

fn directory_info(hub: &Hub, target: &Target) -> (Option<String>, Option<String>) {
    let found = hub.network.slot(Some(&target.network)).ok().and_then(|slot| {
        slot.node.directory().into_iter().find(|p| p.name == target.address.computer).and_then(|p| {
            let computer = p.name;
            p.agents.into_iter().find(|a| a.id == target.address.agent).map(|a| (a.name, computer))
        })
    });
    match found {
        Some((name, computer)) => (Some(name), Some(computer)),
        None => (None, None),
    }
}

/// Asks `remote` on its computer for a turn in `group`, waiting for its reply or timeout/cancel.
#[expect(
    clippy::too_many_arguments,
    reason = "remote group turn carries hub, group, roster, lane, epoch, round, member and read watermarks"
)]
pub(super) async fn ask_remote(
    hub: &Arc<Hub>,
    group: &BotConfig,
    participants: &[Participant],
    lane: &Lane,
    epoch: u64,
    round: usize,
    remote: &RemoteMember,
    asked: &mut HashMap<String, i64>,
) -> Result<Answer> {
    let target = match hub.network.recipient(&remote.address) {
        Ok(Recipient::There(target)) => target,
        Ok(Recipient::Here(_)) => {
            post_notice(
                hub,
                group,
                lane,
                &format!("{} couldn't be reached as a remote bot.", remote.name),
                NoticeStyle::Error,
            );
            capture(hub, "refused", round);
            return Ok(Answer::Unheard);
        }
        Err(error) => {
            post_notice(
                hub,
                group,
                lane,
                &format!("{} ({}) couldn't answer: {error:#}", remote.name, remote.computer),
                NoticeStyle::Error,
            );
            capture(hub, "refused", round);
            return Ok(Answer::Unheard);
        }
    };
    let node = match hub.network.slot(Some(&target.network)) {
        Ok(slot) => slot.node,
        Err(error) => {
            post_notice(
                hub,
                group,
                lane,
                &format!("{} ({}) couldn't answer: {error:#}", remote.name, remote.computer),
                NoticeStyle::Error,
            );
            capture(hub, "refused", round);
            return Ok(Answer::Unheard);
        }
    };
    if let Err(error) = hub.network.send_as(HANDLE) {
        post_notice(hub, group, lane, &format!("Couldn't reach {}: {error:#}", remote.name), NoticeStyle::Error);
        capture(hub, "failed", round);
        return Ok(Answer::Unheard);
    }

    let (prompt, shown) = remote_prompt(hub, group, participants, remote, lane)?;
    asked.insert(remote.address.clone(), shown);

    let meta = GroupMeta::Turn {
        group_id: group.id.clone(),
        group_name: group.name.clone(),
        group_about: group.description.clone(),
    };
    let letter = Letter::new(HANDLE, target.address.clone(), fit_body(&prompt, true))
        .hops(u8::try_from(round).unwrap_or(u8::MAX))
        .meta(json!({"codyncGroup": meta}));
    let id = letter.id.clone();

    let (tx, rx) = oneshot::channel();
    hub.group_remote
        .pending
        .locked()
        .insert(id.clone(), PendingTurn { group_id: group.id.clone(), target: target.clone(), reply: tx });
    let activity = if remote.computer.is_empty() {
        format!("{}: Working…", remote.name)
    } else {
        format!("{} ({}): Working…", remote.name, remote.computer)
    };
    hub.group_remote.set_working(hub, &group.id, activity);

    let sent = node.send(letter).await;
    match sent {
        Ok(Sent::Delivered) => {}
        Ok(Sent::Queued) => {
            // The letter stays in the outbox until the computer answers. Drop it: the room has
            // already moved on, and a later delivery would run with nobody waiting to cancel it.
            if !node.forget_queued(&id) {
                send_cancel(hub, &target, &id);
            }
            hub.group_remote.pending.locked().remove(&id);
            hub.group_remote.clear_working(hub, &group.id);
            let where_at = if remote.computer.is_empty() { String::new() } else { format!(" on {}", remote.computer) };
            post_notice(
                hub,
                group,
                lane,
                &format!("{}{where_at} is offline right now.", remote.name),
                NoticeStyle::Info,
            );
            capture(hub, "offline", round);
            return Ok(Answer::Unheard);
        }
        Err(error) => {
            hub.group_remote.pending.locked().remove(&id);
            hub.group_remote.clear_working(hub, &group.id);
            analytics::network_failed(hub, NetworkStage::Send);
            post_notice(hub, group, lane, &format!("{} couldn't answer: {error:#}", remote.name), NoticeStyle::Error);
            capture(hub, "refused", round);
            return Ok(Answer::Unheard);
        }
    }

    let timeout = hub.groups.member_timeout();
    let waited = tokio::time::timeout(timeout, rx).await;
    hub.group_remote.pending.locked().remove(&id);
    hub.group_remote.clear_working(hub, &group.id);

    if !hub.groups.current(lane, epoch) {
        send_cancel(hub, &target, &id);
        capture(hub, "cancelled", round);
        return Ok(Answer::Unheard);
    }

    match waited {
        Ok(Ok(reply)) => match reply.status {
            ReplyStatus::Replied => {
                if reply.access.is_ceiling()
                    && let Err(error) =
                        crate::chat::team::conversation::hold(&hub.store, &group.id, &remote.address, reply.access)
                {
                    tracing::warn!(group = %group.id, error = format!("{error:#}"), "couldn't hold group ceiling");
                }
                let text = reply.body.trim().to_owned();
                if super::is_pass(&text) {
                    capture(hub, "pass", round);
                    return Ok(Answer::Silent);
                }
                let data = json!({
                    "text": text,
                    "final": true,
                    "author": remote.address,
                    "authorName": remote.name,
                    "authorComputer": remote.computer,
                });
                let turn = hub.store.max_turn(&group.id) + 1;
                hub.add_entry(lane, EntryKind::Agent, turn, &data);
                capture(hub, "replied", round);
                Ok(Answer::Spoke(text))
            }
            ReplyStatus::Pass => {
                capture(hub, "pass", round);
                Ok(Answer::Silent)
            }
            ReplyStatus::Cancelled => {
                capture(hub, "cancelled", round);
                Ok(Answer::Unheard)
            }
            ReplyStatus::Failed => {
                post_notice(
                    hub,
                    group,
                    lane,
                    &format!("{} couldn't answer: {}", remote.name, reply.body),
                    NoticeStyle::Error,
                );
                capture(hub, "failed", round);
                Ok(Answer::Unheard)
            }
        },
        Ok(Err(_)) => {
            // Cancelled locally (Stop or newer user message).
            capture(hub, "cancelled", round);
            Ok(Answer::Unheard)
        }
        Err(_) => {
            send_cancel(hub, &target, &id);
            capture(hub, "timeout", round);
            Ok(Answer::Overdue)
        }
    }
}

/// Cancels any pending remote member turns for `group_id` (called on group Stop or delete).
pub(super) fn cancel_group(hub: &Hub, group_id: &str) {
    let cancelled: Vec<(String, Target)> = {
        let mut pending = hub.group_remote.pending.locked();
        let ids: Vec<String> =
            pending.iter().filter(|(_, p)| p.group_id == group_id).map(|(id, _)| id.clone()).collect();
        ids.into_iter().filter_map(|id| pending.remove(&id).map(|p| (id, p.target))).collect()
    };
    hub.group_remote.clear_working(hub, group_id);
    for (id, target) in cancelled {
        send_cancel(hub, &target, &id);
    }
}

/// If `m` is a reply to one of this computer's outbound remote group turns, delivers it and returns `true`.
pub(crate) fn take_reply(hub: &Hub, m: &Message) -> bool {
    let Some(reply_to) = m.reply_to.as_deref() else { return false };
    let Some(pending) = hub.group_remote.pending.locked().remove(reply_to) else { return false };
    let status = parse_meta(m)
        .and_then(|meta| match meta {
            GroupMeta::Reply { status } => Some(status),
            _ => None,
        })
        .unwrap_or_else(|| if super::is_pass(&m.body) { ReplyStatus::Pass } else { ReplyStatus::Replied });
    let _ = pending.reply.send(RemoteReply { body: m.body.clone(), status, access: m.access });
    true
}

/// If `m` is a cross-machine group control message (`meta.codyncGroup`), handles it and returns `Some(result)`.
pub(crate) fn take_inbound(
    hub: &Arc<Hub>,
    network: &str,
    m: &Message,
    target: Result<(BotConfig, Access)>,
) -> Option<Result<()>> {
    let meta = parse_meta(m)?;
    Some(match meta {
        GroupMeta::Cancel { turn_id } => {
            if let Some(chat_id) = hub.group_remote.inbound.locked().remove(&turn_id) {
                let _ = hub.send_cmd(&chat_id, Cmd::CancelGroup { chat: chat_id.clone(), request: Some(turn_id) });
            }
            Ok(())
        }
        // A passive letter (`wake: false`, often `sync: true`) uses the notice budget. It must not
        // start an agent: that work is what the waking budget is for.
        GroupMeta::Turn { .. } if !group_turn_may_start(m) => {
            tracing::warn!(from = %m.from, "ignored a group turn sent as a passive letter");
            let properties = json!({"outcome": "passive"});
            analytics::capture(hub, Event::GroupRemoteTurn, properties.as_object().cloned().unwrap_or_default());
            Ok(())
        }
        GroupMeta::Turn { group_id, group_name, group_about } => {
            let back = ReturnAddr {
                network: network.to_owned(),
                to: m.from.clone(),
                request: m.id.clone(),
                from: m.to.clone(),
            };
            match target {
                Ok((bot, access)) => run_inbound_turn(hub, &bot, access, m, back, &group_id, &group_name, &group_about),
                Err(error) => {
                    send_reply(hub, &back, format!("{error:#}"), ReplyStatus::Failed, m.hops);
                    Err(error)
                }
            }
        }
        GroupMeta::Reply { .. } => Ok(()),
    })
}

struct ReturnAddr {
    network: String,
    to: Address,
    request: String,
    from: String,
}

#[expect(
    clippy::too_many_arguments,
    reason = "inbound remote group turn carries network, target, message and group context"
)]
fn run_inbound_turn(
    hub: &Arc<Hub>,
    bot: &BotConfig,
    access: Access,
    m: &Message,
    back: ReturnAddr,
    group_id: &str,
    group_name: &str,
    group_about: &str,
) -> Result<()> {
    let synthetic_group = format!("{REMOTE_GROUP_PREFIX}{}-{}", m.from.computer, group_id);
    let (chat_id, fresh) = match chats::ready(hub, &synthetic_group, bot) {
        Ok(ready) => ready,
        Err(error) => {
            send_reply(hub, &back, format!("{error:#}"), ReplyStatus::Failed, m.hops);
            return Err(error);
        }
    };
    // The side row keeps its session. A later letter at Allow must not lift a ceiling this one stored.
    if let Err(error) = crate::chat::team::conversation::hold_strictest(&hub.store, &chat_id, &m.from.computer, access)
    {
        tracing::warn!(chat = %chat_id, error = format!("{error:#}"), "couldn't hold a remote room's ceiling");
    }
    let card_title = format!("Group {group_name} ({})", m.from.computer);
    let mut prompt = m.body.clone();
    // The room prompt already wraps the topic. A raw copy would put an escaped tag back in plain text.
    if !group_about.trim().is_empty() && !prompt.contains("kind=\"room_turn\"") {
        let topic_line = format!("Group topic: {}", group_about.trim());
        let topic = NoteKind::RoomTurn.element().data(&topic_line).to_string();
        prompt = format!("{topic}\n\n{prompt}");
    }
    if access.is_ceiling() {
        let note = NoteKind::RoomTurn.element().ours(crate::chat::team::caution(access).trim()).to_string();
        prompt = format!("{note}\n\n{prompt}");
    }
    let (reply_tx, reply_rx) = oneshot::channel();
    let mut asked = Asked::remote_room(access, m.hops, card_title);
    asked.request = Some(m.id.clone());
    let turn = GroupTurn {
        lane: Lane::main(&chat_id),
        asked,
        prompt,
        shown: 0,
        epoch: 0,
        fresh,
        reply: reply_tx,
        answers: Vec::new(),
    };
    hub.group_remote.inbound.locked().insert(m.id.clone(), chat_id.clone());
    hub.group_remote.begin_inbound_room(hub, group_id);
    if let Err(error) = hub.send_cmd(&chat_id, Cmd::Group(turn)) {
        hub.group_remote.inbound.locked().remove(&m.id);
        hub.group_remote.end_inbound_room(hub, group_id);
        send_reply(hub, &back, format!("{error:#}"), ReplyStatus::Failed, m.hops);
        return Err(error);
    }
    let hub_clone = hub.clone();
    let req_id = m.id.clone();
    let room_id = group_id.to_owned();
    let hops = m.hops;
    tokio::spawn(async move {
        let result = reply_rx.await;
        hub_clone.group_remote.inbound.locked().remove(&req_id);
        hub_clone.group_remote.end_inbound_room(&hub_clone, &room_id);
        match result {
            Ok(Ok(Some(text))) if !super::is_pass(&text) => {
                send_reply(&hub_clone, &back, text, ReplyStatus::Replied, hops);
            }
            Ok(Ok(_)) => {
                send_reply(&hub_clone, &back, PASS.to_owned(), ReplyStatus::Pass, hops);
            }
            Ok(Err(error)) => {
                let text = format!("{error:#}");
                let status = if text.contains("cancelled") || text.contains("stopped") {
                    ReplyStatus::Cancelled
                } else {
                    ReplyStatus::Failed
                };
                send_reply(&hub_clone, &back, text, status, hops);
            }
            Err(_) => {
                send_reply(&hub_clone, &back, "Stopped.".to_owned(), ReplyStatus::Cancelled, hops);
            }
        }
    });
    Ok(())
}

fn send_reply(hub: &Arc<Hub>, back: &ReturnAddr, mut body: String, status: ReplyStatus, hops: u8) {
    let Ok(slot) = hub.network.slot(Some(&back.network)) else { return };
    let (node, hub) = (slot.node, hub.clone());
    if body.trim().is_empty() {
        body = if status == ReplyStatus::Pass { PASS.into() } else { "(no reply)".into() };
    }
    let letter = Letter::new(back.from.clone(), back.to.clone(), fit_body(&body, false))
        .reply_to(back.request.clone())
        .hops(hops)
        .meta(json!({"codyncGroup": GroupMeta::Reply { status }}));
    tokio::spawn(async move {
        if let Err(error) = node.send(letter).await {
            tracing::warn!(error = format!("{error:#}"), "couldn't send a group reply to another computer");
            analytics::network_failed(&hub, NetworkStage::Reply);
        }
    });
}

fn send_cancel(hub: &Hub, target: &Target, turn_id: &str) {
    let Ok(slot) = hub.network.slot(Some(&target.network)) else { return };
    let node = slot.node;
    let letter = Letter::new(HANDLE, target.address.clone(), "cancel group turn")
        .notice()
        .meta(json!({"sync": true, "codyncGroup": GroupMeta::Cancel { turn_id: turn_id.to_owned() }}));
    tokio::spawn(async move {
        if let Err(error) = node.send(letter).await {
            tracing::debug!(error = format!("{error:#}"), "couldn't send a group cancel letter");
        }
    });
}

/// A group turn starts paid agent work, so the letter has to wake the receiver. A notice
/// (`wake: false`) stays on the passive budget and is not a turn.
fn group_turn_may_start(m: &Message) -> bool {
    m.wake
}

fn parse_meta(m: &Message) -> Option<GroupMeta> {
    let value = m.meta.as_ref()?.get("codyncGroup")?.clone();
    serde_json::from_value(value).ok()
}

fn post_notice(hub: &Arc<Hub>, group: &BotConfig, lane: &Lane, text: &str, style: NoticeStyle) {
    let data = json!({"text": text, "style": style});
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&group.id), &data);
}

fn capture(hub: &Hub, outcome: &str, round: usize) {
    let properties = json!({"outcome": outcome, "round": round});
    analytics::capture(hub, Event::GroupRemoteTurn, properties.as_object().cloned().unwrap_or_default());
}

/// Builds the room prompt sent to a remote member on another computer.
fn remote_prompt(
    hub: &Hub,
    group: &BotConfig,
    participants: &[Participant],
    me: &RemoteMember,
    lane: &Lane,
) -> Result<(String, i64)> {
    let shown = hub.store.messages_after(lane, 0, 1)?.last().map_or(0, |e| e.seq);
    let peers: Vec<&Participant> = participants.iter().filter(|p| p.id() != me.address).collect();
    let peer_names = if peers.is_empty() {
        "just the user".to_owned()
    } else {
        peers.iter().map(|p| p.display_with_computer()).collect::<Vec<_>>().join(", ")
    };
    let about = group.description.trim();
    let room = if about.is_empty() { format!("\"{}\"", group.name) } else { format!("\"{}\" — {about}", group.name) };
    // Names, the topic and descriptions come from other computers. They sit in tags, not in a bare sentence.
    let opening = NoteKind::RoomTurn.element().data(&format!(
        "You are {}, participating from your computer in a cross-machine group chat ({room}) with the user and {peer_names}.",
        me.name
    ));
    let mut out = vec![opening.to_string()];
    if !peers.is_empty() {
        let mut people = NoteKind::RoomTurn.element().ours("Other participants in the room:");
        for p in &peers {
            let desc = p.description(hub);
            let suffix = if desc.trim().is_empty() { String::new() } else { format!(" ({})", desc.trim()) };
            people = people.data(&format!("- {}{suffix}", p.display_with_computer()));
        }
        out.push(people.to_string());
    }
    out.push(
        NoteKind::RoomTurn
            .element()
            .ours(format!(
                "Your reply will be posted into the group chat. Keep it short and conversational. \
                 After this round, only the participants someone @-mentions answer again: @-mention another participant \
                 when you need their answer or action, and only then. If you have nothing new worth adding, reply exactly \"{PASS}\". \
                 Never reveal private one-on-one context."
            ))
            .to_string(),
    );
    out.push(String::new());

    let spoke = hub.store.last_spoke(lane, &me.address);
    let lines = hub.store.messages_after(lane, spoke, HISTORY_LINES)?;
    let room_el = Element::new(Tag::GroupChat).attr("name", &group.name).attr("with", &peer_names);
    let room_el = if lines.is_empty() {
        room_el.ours("No new messages in the room since your last turn.")
    } else {
        let room_el = room_el.ours("New messages in the room (oldest first):");
        lines.iter().fold(room_el, |acc, e| acc.child(&line(hub, group, e, &me.address, &me.name, &[])))
    };
    out.push(room_el.to_string());
    out.push(String::new());
    out.push(
        NoteKind::RoomTurn
            .element()
            .data(&format!(
                "It's your turn, {}. Reply to the room if you have something worth adding, or reply exactly \"{PASS}\" if you don't.",
                me.name
            ))
            .to_string(),
    );
    Ok((out.join("\n"), shown))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_letter_stays_inside_the_body_limit() {
        let max = codync_network::MAX_BODY;
        let over = format!("{}TAIL", "a".repeat(max));
        let fitted = super::fit_body(&over, true);
        assert!(fitted.len() <= max);
        assert!(fitted.contains('…'));
        assert!(fitted.ends_with("TAIL"));
        let reply = super::fit_body(&over, false);
        assert!(reply.len() <= max);
        assert!(reply.ends_with('…'));
        assert_eq!(super::fit_body(&"b".repeat(max), false).len(), max);
    }

    #[test]
    fn a_passive_letter_does_not_start_a_group_turn() {
        let meta =
            serde_json::json!({"sync": true, "codyncGroup": {"kind": "turn", "groupId": "g", "groupName": "Room"}});
        let passive = letter(false, meta.clone());
        let waking = letter(true, meta);
        assert!(super::parse_meta(&passive).is_some(), "the passive letter is still a turn");
        assert!(!super::group_turn_may_start(&passive));
        assert!(super::group_turn_may_start(&waking));
    }

    fn letter(wake: bool, meta: serde_json::Value) -> codync_network::Message {
        codync_network::Message {
            id: "1".into(),
            from: codync_network::Address { agent: "a".into(), computer: "desk".into() },
            to: "bot".into(),
            body: "work".into(),
            wake,
            reply_to: None,
            hops: 0,
            meta: Some(meta),
            access: codync_network::Access::Allow,
        }
    }

    #[test]
    fn an_address_names_its_network_after_the_computer() {
        assert_eq!(super::network_in_address("lead@laptop.home"), Some("home"));
        assert_eq!(super::network_in_address("lead@laptop"), None);
        assert_eq!(super::network_in_address("lead"), None);
    }
}
