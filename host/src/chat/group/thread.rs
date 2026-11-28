//! A member's reply thread in a group: the bot answering that one group, so the room never waits on the bot's own
//! chat and the chat never waits on the room. One per (member, group), with its own actor, agent process and session,
//! kept across room turns so it remembers the room, and started over after [`MAX_TURNS`] of them. It is a thread bot
//! (`BotConfig::is_room`) outside the bot's box: no task, no seat under `maxThreads`, no report. It carries the bot's
//! instructions and memory, and since it doesn't see the bot's chat, each room turn shows it what was said there
//! lately and the work the bot has under way ([`snapshot`]).

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::store::{BotConfig, Lane, ROOM_PREFIX, now_ms};
use anyhow::Result;
use std::sync::Arc;

/// Room turns one session of a reply thread takes; the next starts a new one, which reads more of the room.
const MAX_TURNS: u32 = 60;
/// Messages of the bot's own chat a room turn is shown at most, and how much of each.
const SNAPSHOT_LINES: i64 = 6;
const SNAPSHOT_CHARS: usize = 300;

/// The reply thread's id for `member` in `group`: known without a lookup, so one thread per pair.
pub fn id(group: &str, member: &str) -> String {
    format!("{ROOM_PREFIX}{group}.{member}")
}

fn turns_key(thread: &str) -> String {
    format!("room.turns.{thread}")
}

/// `member` as its reply thread in a group sees itself: the bot as the user set it up, without what stays with its
/// chat (its place in the roster, its alerts, one screen and one team, like any thread's).
fn config(member: &BotConfig, id: String, created_at: i64) -> BotConfig {
    BotConfig {
        id,
        thread_of: Some(member.id.clone()),
        created_at,
        // Its alerts are the group's (`chat::group`).
        notify: Some(false),
        lead: false,
        pinned: false,
        position: 0,
        section: None,
        auto_name: false,
        created_by: None,
        offered_to_network: false,
        reachable_by_assistants: false,
        computer: false,
        manage_team: false,
        shared_memory: Some(crate::chat::memory::shared(member)),
        thread_agent: None,
        thread_fallbacks: Vec::new(),
        ..member.clone()
    }
}

/// The reply thread of `member` in `group`, ready for a room turn: its row follows the member's setup (sent to its
/// actor when it changed), its actor runs, and a session that took [`MAX_TURNS`] starts over. Its id, and whether its
/// session is new (it then reads the room's recent lines, not only those since it last spoke).
pub fn ready(hub: &Arc<Hub>, group: &str, member: &BotConfig) -> Result<(String, bool)> {
    let id = id(group, &member.id);
    let saved = hub.store.bot(&id)?.filter(|row| !row.deleted).map(|row| row.config);
    let mut cfg = config(member, id.clone(), saved.as_ref().map_or_else(now_ms, |s| s.created_at));
    if let Some(saved) = &saved {
        // A worktree or a fallback the thread moved to is its own.
        cfg.cwd.clone_from(&saved.cwd);
    }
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
    let key = turns_key(&id);
    let mut turns: u32 =
        if saved.is_some() { hub.store.kv_get(&key).and_then(|v| v.parse().ok()).unwrap_or(0) } else { 0 };
    if turns >= MAX_TURNS {
        hub.send_cmd(&id, Cmd::NewSession)?;
        turns = 0;
    }
    hub.store.kv_set(&key, &(turns + 1).to_string())?;
    Ok((id, turns == 0))
}

/// `member` left `group` (or one of them was deleted): its reply thread there goes, session and all.
pub fn forget(hub: &Hub, group: &str, member: &str) {
    let id = id(group, member);
    if hub.store.bot(&id).ok().flatten().is_some()
        && let Err(error) = hub.delete_bot(&id)
    {
        tracing::warn!(thread = %id, error = format!("{error:#}"), "couldn't remove a group reply thread");
    }
    let _ = hub.store.kv_delete(&turns_key(&id));
}

/// What a room turn is told of the bot's own chat, which its reply thread doesn't see: the messages there since the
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
