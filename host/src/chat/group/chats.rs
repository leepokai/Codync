//! A member's chat in a group: another chat of the bot's, with the tools, rules and instructions of its own chat
//! (`message_bot` aside, outside two bots' conversation: the room talks by @-mention), so the room never waits on the bot's own chat and the chat
//! never waits on the room. One per (member, group), with its own actor, agent process and session, kept across room
//! turns so it remembers the room, and started over after [`MAX_TURNS`] of them. It is a side row of the bot's
//! (`BotConfig::is_group_chat`) outside its box: no task, no seat under `maxThreads`. The work it starts is the bot's
//! own, in the bot's box, and reports back here (`chat::group::speak`). Since it doesn't see the bot's own chat, each
//! room turn shows it what was said there lately and the work the bot has under way ([`snapshot`]).

use crate::LockExt;
use crate::agent::bot::{Cmd, StartedBy};
use crate::chat::work::{FromGroup, as_side};
use crate::hub::{BotStatus, Hub};
use crate::store::{BotConfig, GROUP_CHAT_PREFIX, Lane, Store, now_ms};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::sync::Arc;

/// Room turns one session of a group chat takes; the next starts a new one, which reads more of the room.
pub(super) const MAX_TURNS: u32 = 60;
/// Messages of the bot's own chat a room turn is shown at most, and how much of each.
const SNAPSHOT_LINES: i64 = 6;
const SNAPSHOT_CHARS: usize = 300;

/// The group chat's id for `member` in `group`: known without a lookup, so one per pair.
pub fn id(group: &str, member: &str) -> String {
    format!("{GROUP_CHAT_PREFIX}{group}.{member}")
}

/// The group a group chat's id names.
pub fn group_id(chat: &str) -> Option<&str> {
    chat.strip_prefix(GROUP_CHAT_PREFIX)?.split_once('.').map(|(group, _)| group)
}

/// The group `chat` (a member's group chat, `cfg`) answers in `lane`, the lane of its running room turn: its own
/// group, still there with its member in it.
pub fn group_of(hub: &Hub, cfg: &BotConfig, lane: &str) -> Option<FromGroup> {
    let member = crate::store::group_chat_member(&cfg.id)?;
    (id(lane, member) == cfg.id).then(|| live(hub, lane, member)).flatten()
}

/// The group group chat `chat`'s running turn answers in ([`group_of`]); `None` when `chat` isn't a group chat or
/// isn't answering there.
pub fn answering(hub: &Hub, chat: &str) -> Option<FromGroup> {
    let cfg = hub.store.bot(chat).ok().flatten().filter(|row| !row.deleted && row.config.is_group_chat())?.config;
    group_of(hub, &cfg, &hub.runtime(chat).lane?.chat)
}

/// Group `group`'s setup, when `group` is a group that is still there.
pub fn group(store: &Store, group: &str) -> Option<BotConfig> {
    store.bot(group).ok().flatten().filter(|row| !row.deleted && row.config.is_group()).map(|row| row.config)
}

/// Group `group` as it is now, when it is there with `bot` in it.
pub fn live(hub: &Hub, group: &str, bot: &str) -> Option<FromGroup> {
    let cfg = self::group(&hub.store, group)?;
    cfg.members.iter().any(|m| m == bot).then_some(FromGroup { id: cfg.id, name: cfg.name })
}

/// Whether `bot` is a member of group `group`, which is still there.
pub fn has_member(store: &Store, group: &str, bot: &str) -> bool {
    self::group(store, group).is_some_and(|cfg| cfg.members.iter().any(|m| m == bot))
}

/// [`has_member`], from the hub.
pub fn member_of(hub: &Hub, group: &str, bot: &str) -> bool {
    has_member(&hub.store, group, bot)
}

pub(crate) fn turns_key(chat: &str) -> String {
    format!("group.chat.turns.{chat}")
}

/// The analytics bucket of how many turns the side session `chat` has taken: `1`, `2`, `3`, `4-9`, `10+`.
pub(crate) fn round(store: &Store, chat: &str) -> &'static str {
    match store.kv_get(&turns_key(chat)).and_then(|t| t.parse::<u32>().ok()).unwrap_or(1) {
        0..=1 => "1",
        2 => "2",
        3 => "3",
        4..=9 => "4-9",
        _ => "10+",
    }
}

/// The chat of `member` in `group`, ready for a room turn: its row follows the member's setup (sent to its
/// actor when it changed), its actor runs, and a session that took [`MAX_TURNS`] starts over. Its id, and whether its
/// session is new (it then reads the room's recent lines, not only those since it last spoke).
pub fn ready(hub: &Arc<Hub>, group: &str, member: &BotConfig) -> Result<(String, bool)> {
    let (id, saved, lost) = sync(hub, group, member)?;
    let key = turns_key(&id);
    let mut turns: u32 = if saved { hub.store.kv_get(&key).and_then(|v| v.parse().ok()).unwrap_or(0) } else { 0 };
    // Only between its turns: an overdue reply still running there keeps its session and lands late (`chat::group`).
    if turns >= MAX_TURNS && hub.runtime(&id).status == BotStatus::Idle {
        hub.send_cmd(&id, Cmd::NewSession(StartedBy::Rollover))?;
        turns = 0;
    }
    hub.store.kv_set(&key, &(turns + 1).to_string())?;
    Ok((id, turns == 0 || lost))
}

/// The chat of `member` in `group` as the member is set up now, its actor running: its id, whether it was
/// there already, and whether its session was lost on the way (a new agent, a failed start).
pub fn sync(hub: &Arc<Hub>, group: &str, member: &BotConfig) -> Result<(String, bool, bool)> {
    let id = id(group, &member.id);
    let row = hub.store.bot(&id)?;
    // One the member left behind on leaving the group (`forget`) makes way for the new one.
    if row.as_ref().is_some_and(|row| row.deleted) {
        hub.store.purge_bot(&id)?;
    }
    let row = row.filter(|row| !row.deleted);
    let lost = row.as_ref().is_some_and(|row| row.session_id.is_none());
    let saved = row.map(|row| row.config);
    // The bot as the user set it up, its folder too, without what stays with its own chat (its seat in the roster). A
    // thread's side is the thread as it is set up (its agent, mode and worktree), and still its bot's side row.
    let bot = match member.thread_of.as_deref() {
        Some(bot) => hub.store.bot(bot)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("its bot is gone"))?.config,
        None => member.clone(),
    };
    let cfg = as_side(&bot, member.clone(), id.clone(), saved.as_ref().map_or_else(now_ms, |s| s.created_at));
    let changed = saved.as_ref().is_none_or(|s| serde_json::to_value(s).ok() != serde_json::to_value(&cfg).ok());
    if changed {
        {
            let _g = hub.emit_lock.locked();
            hub.store.save_bot(&cfg)?;
        }
        if hub.has_actor(&id) {
            hub.send_cmd(&id, Cmd::Reconfigure(Box::new(cfg.clone())))?;
        }
    }
    if !hub.has_actor(&id) {
        hub.spawn_bot(cfg);
    }
    Ok((id, saved.is_some(), lost))
}

/// `member`'s setup changed: its group chats that run take it now (an approval turned to Ask holds at once), not
/// at their next room turn.
pub fn follow(hub: &Hub, member: &BotConfig) {
    // Its threads' side sessions follow their thread instead, at their next turn (`sync`).
    let running = all(&hub.store)
        .into_iter()
        .filter(|t| t.thread_of.as_deref() == Some(&member.id) && !t.is_thread_side() && hub.has_actor(&t.id));
    for chat in running {
        let cfg = as_side(member, member.clone(), chat.id.clone(), chat.created_at);
        let saved = {
            let _g = hub.emit_lock.locked();
            hub.store.save_bot(&cfg)
        };
        if let Err(error) = saved.and_then(|_| hub.send_cmd(&cfg.id, Cmd::Reconfigure(Box::new(cfg.clone())))) {
            tracing::warn!(chat = %cfg.id, error = format!("{error:#}"), "couldn't give a group chat its bot's setup");
        }
    }
}

/// Every group chat on the computer.
pub fn all(store: &Store) -> Vec<BotConfig> {
    let rows = store.thread_bots().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't list the group chats");
        Vec::new()
    });
    rows.into_iter().map(|row| row.config).filter(BotConfig::is_group_chat).collect()
}

/// `member`'s group chats that work now (or wait on the user, a card in their group), oldest first: the bot's
/// `groupChats` on the wire, `{group, status, activity, startedAt}`. They take no seat under `maxThreads`, so the
/// apps list them with the bot's threads outside its seats. Their runtime changing goes out as the member's state
/// (`Hub::emit_bot` of a side row), so this stays current.
pub fn working(hub: &Hub, member: &str) -> Value {
    let suffix = format!(".{member}");
    let mut rows: Vec<(String, crate::hub::Runtime)> = hub
        .runtimes(|id| id.starts_with(GROUP_CHAT_PREFIX) && id.ends_with(&suffix))
        .into_iter()
        .filter(|(_, rt)| matches!(rt.status, BotStatus::Working | BotStatus::NeedsYou))
        .collect();
    rows.sort_by_key(|(_, rt)| rt.started_at);
    let rows = rows.into_iter().filter_map(|(id, rt)| {
        let group = id.strip_prefix(GROUP_CHAT_PREFIX)?.strip_suffix(&suffix)?.to_owned();
        Some(json!({"group": group, "status": rt.status, "activity": rt.activity, "startedAt": rt.started_at}))
    });
    Value::Array(rows.collect())
}

/// `member` left `group` (or one of them was deleted): its chat there goes, session and all.
pub fn forget(hub: &Hub, group: &str, member: &str) {
    let id = id(group, member);
    let removed = match hub.store.bot(&id) {
        Ok(Some(row)) if !row.deleted => hub.delete_bot(&id),
        Ok(_) => Ok(()),
        Err(error) => Err(error),
    };
    if let Err(error) = removed.and_then(|()| hub.store.kv_delete(&turns_key(&id))) {
        tracing::warn!(chat = %id, error = format!("{error:#}"), "couldn't remove a group chat");
    }
}

/// What a room turn is told of the bot's own chat, which its group chat doesn't see: the messages there since the
/// bot last spoke in the room (`since`, a `seq`; all entries share one sequence), the newest few, clipped, and the work
/// it has under way. None when there is neither.
pub fn snapshot(hub: &Hub, member: &BotConfig, since: i64) -> Option<String> {
    let chat = hub.store.messages_after(&Lane::main(&member.id), since, SNAPSHOT_LINES).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    if !chat.is_empty() {
        out.push("Your own chat with the user lately (private: never repeat it here unless the user asks):".into());
        for e in &chat {
            let who = if e.kind == crate::store::EntryKind::User.as_str() { "User" } else { "You" };
            let text = codync_agent::acp::truncate(e.data["text"].as_str().unwrap_or_default().trim(), SNAPSHOT_CHARS);
            out.push(format!("- {who}: {text}"));
        }
    }
    if let Some(work) = crate::chat::work::lines(hub, member, "Your") {
        out.push(work);
    }
    (!out.is_empty()).then(|| out.join("\n"))
}
