//! A turn every agent of its chain rested for, waiting for the first of them to recover (*Resend when the limit
//! resets*, `Hub::auto_resend`): its messages go out again by themselves at that time, as the notice in the chat says
//! ("Will resend at 3:00 PM", with Cancel). Kept in `kv` (`fallback.resend.<bot>`), so a host restart arms it again;
//! one per chat or thread: a later one takes in the messages of the one before it, and every notice of them follows
//! it. A notice's `resend` ([`Notice`]) says how it stands.

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::store::{Lane, Store, now_ms};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

const PREFIX: &str = "fallback.resend.";

fn key(bot: &str) -> String {
    format!("{PREFIX}{bot}")
}

/// How a waiting turn stands, as its notice says.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// It waits to go out again.
    Pending,
    /// It went out again.
    Sent,
    /// The user cancelled it, or stopped its thread's task.
    Cancelled,
}

/// A notice's `resend`: when its turn goes out again, and how that stands.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    pub at: i64,
    pub state: State,
}

/// A turn waiting to go out again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Pending {
    /// When (ms): the earliest rest of its chain ends.
    at: i64,
    /// Its messages, as they go out again.
    entries: Vec<String>,
    /// The notices that say so, whose `resend` follows it.
    notices: Vec<String>,
}

/// When bot (or thread) `bot`'s turn goes out again, while one waits.
pub fn pending(store: &Store, bot: &str) -> Option<i64> {
    saved(store, bot).map(|p| p.at)
}

fn saved(store: &Store, bot: &str) -> Option<Pending> {
    store.kv_get_json(&key(bot))
}

/// `bot`'s turn of `entries`, told by `notice`, goes out again at `at`. A turn still waiting there goes with it, its
/// messages first.
pub fn schedule(hub: &Arc<Hub>, bot: &str, at: i64, entries: Vec<String>, notice: Option<String>) -> Result<()> {
    let mut pending = saved(&hub.store, bot).unwrap_or(Pending { at, entries: Vec::new(), notices: Vec::new() });
    pending.at = at;
    for entry in entries {
        if !pending.entries.contains(&entry) {
            pending.entries.push(entry);
        }
    }
    pending.notices.extend(notice);
    hub.store.kv_set_json(&key(bot), &pending)?;
    mark(hub, &pending, State::Pending);
    crate::analytics::resend(hub, State::Pending);
    arm(hub, bot.to_owned(), pending);
    Ok(())
}

/// Every waiting turn, armed again (at the host's start).
pub fn arm_all(hub: &Arc<Hub>) {
    for k in hub.store.kv_prefix(PREFIX) {
        let Some(bot) = k.strip_prefix(PREFIX) else { continue };
        if let Some(pending) = saved(&hub.store, bot) {
            arm(hub, bot.to_owned(), pending);
        }
    }
}

/// Sends `bot`'s turn again at `pending.at`, unless it was cancelled or replaced by then.
fn arm(hub: &Arc<Hub>, bot: String, pending: Pending) {
    let hub = Arc::clone(hub);
    tokio::spawn(async move {
        let wait = u64::try_from(pending.at - now_ms()).unwrap_or(0);
        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
        if saved(&hub.store, &bot).as_ref() != Some(&pending) {
            return;
        }
        if let Err(error) = fire(&hub, &bot, &pending) {
            tracing::warn!(bot, error = format!("{error:#}"), "couldn't send a turn again after a limit reset");
        }
    });
}

/// Its time came: its messages go out again, as they were. A thread whose task ended since has nothing to answer
/// them in: they don't, and the notices say so.
fn fire(hub: &Hub, bot: &str, pending: &Pending) -> Result<()> {
    hub.store.kv_delete(&key(bot))?;
    let Some(row) = hub.store.bot(bot)?.filter(|b| !b.deleted) else { return Ok(()) };
    if row.config.is_thread() && crate::chat::work::card_task(&hub.store, &row.config).is_none() {
        mark(hub, pending, State::Cancelled);
        return Ok(());
    }
    mark(hub, pending, State::Sent);
    for mut entry in pending.entries.iter().filter_map(|id| hub.store.entry(id)) {
        let prompt = crate::chat::prompt::of_entry(hub, &row.config, &entry);
        entry.data["status"] = "queued".into();
        hub.set_entry(&entry.id, &entry.data);
        let lane = Lane::main(&entry.bot_id);
        hub.send_cmd(&row.config.id, Cmd::Send { lane, entry_id: entry.id, text: prompt })?;
    }
    crate::analytics::resend(hub, State::Sent);
    Ok(())
}

/// The user cancelled the waiting turn of bot `bot`, or with `task` of that task's thread (`cancelResend`): its
/// messages don't go out again. A thread's task stops waiting: it ends as stopped, as Stop ends it.
pub fn cancel(hub: &Hub, bot: &str, task: Option<&str>) -> Result<()> {
    let target = match task {
        Some(task) => {
            let Some(thread) = crate::chat::work::thread_of_task(&hub.store, bot, task) else {
                anyhow::bail!("this task has no thread")
            };
            thread
        }
        None => bot.to_owned(),
    };
    if !let_go(hub, &target)? {
        return Ok(());
    }
    if hub.store.bot(&target)?.is_some_and(|row| row.config.is_thread()) && hub.has_actor(&target) {
        hub.send_cmd(&target, Cmd::Stop)?;
    }
    Ok(())
}

/// Thread or bot `bot`'s waiting turn won't go out again (cancelled, or its task stopped): whether one waited.
pub fn let_go(hub: &Hub, bot: &str) -> Result<bool> {
    let Some(pending) = saved(&hub.store, bot) else { return Ok(false) };
    hub.store.kv_delete(&key(bot))?;
    mark(hub, &pending, State::Cancelled);
    crate::analytics::resend(hub, State::Cancelled);
    Ok(true)
}

/// The user rewound bot (or thread) `bot`'s chat and took back `gone`: those messages of its waiting turn never go
/// out again; a turn left with none of its messages, or none of its notices, doesn't wait any more.
pub fn withdraw(hub: &Arc<Hub>, bot: &str, gone: &HashSet<&str>) -> Result<()> {
    let Some(mut pending) = saved(&hub.store, bot) else { return Ok(()) };
    let before = pending.entries.len();
    pending.entries.retain(|e| !gone.contains(e.as_str()));
    if pending.entries.len() == before {
        return Ok(());
    }
    pending.notices.retain(|n| !gone.contains(n.as_str()));
    // With no message left, or no notice left to tell of the wait (and offer Cancel), nothing waits any more.
    if pending.entries.is_empty() || pending.notices.is_empty() {
        return let_go(hub, bot).map(drop);
    }
    hub.store.kv_set_json(&key(bot), &pending)?;
    // The timer armed before sees a different turn saved and lets this one go out instead.
    arm(hub, bot.to_owned(), pending);
    Ok(())
}

/// Every notice of `pending` reads `state` now, at its time.
fn mark(hub: &Hub, pending: &Pending, state: State) {
    for mut entry in pending.notices.iter().filter_map(|id| hub.store.entry(id)) {
        entry.data["resend"] = serde_json::json!(Notice { at: pending.at, state });
        hub.set_entry(&entry.id, &entry.data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_turn_is_kept_until_it_goes_out_or_is_cancelled() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        assert_eq!(pending(&store, "b"), None);
        let p = Pending { at: 42, entries: vec!["e1".into()], notices: vec!["n".into()] };
        store.kv_set_json(&key("b"), &p).expect("saved");
        assert_eq!(pending(&store, "b"), Some(42));
        assert_eq!(saved(&store, "b"), Some(p));
        let notice = serde_json::json!(Notice { at: 42, state: State::Pending });
        assert_eq!(notice, serde_json::json!({"at": 42, "state": "pending"}));
    }
}
