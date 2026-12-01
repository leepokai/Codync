//! A turn every agent of its chain rested for, waiting for the first of them to recover (*Resend when the limit
//! resets*, `Hub::auto_resend`): its messages go out again by themselves at that time, as the notice in the chat says
//! ("Will resend at 3:00 PM", with Cancel). Kept in `kv` (`fallback.resend.<bot>`), so a host restart arms it again;
//! one per chat or thread, a later one replacing it. The notice's `resend` says how it stands: `pending`, `sent` or
//! `cancelled`.

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::store::{Lane, Store, now_ms};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const PREFIX: &str = "fallback.resend.";

fn key(bot: &str) -> String {
    format!("{PREFIX}{bot}")
}

/// A turn waiting to go out again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Pending {
    /// When (ms): the earliest rest of its chain ends.
    at: i64,
    /// Its messages, as they go out again.
    entries: Vec<String>,
    /// The notice that says so, whose `resend` follows it.
    notice: Option<String>,
}

/// When bot (or thread) `bot`'s turn goes out again, while one waits.
pub fn pending(store: &Store, bot: &str) -> Option<i64> {
    saved(store, bot).map(|p| p.at)
}

fn saved(store: &Store, bot: &str) -> Option<Pending> {
    serde_json::from_str(&store.kv_get(&key(bot))?).ok()
}

/// `bot`'s turn of `entries`, told by `notice`, goes out again at `at`.
pub fn schedule(hub: &Arc<Hub>, bot: &str, at: i64, entries: Vec<String>, notice: Option<String>) -> Result<()> {
    let pending = Pending { at, entries, notice };
    hub.store.kv_set(&key(bot), &serde_json::to_string(&pending)?)?;
    crate::analytics::resend(hub, crate::analytics::Resend::Scheduled);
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

/// Its time came: its messages go out again, as they were.
fn fire(hub: &Hub, bot: &str, pending: &Pending) -> Result<()> {
    hub.store.kv_delete(&key(bot))?;
    mark(hub, pending.notice.as_deref(), "sent");
    for mut entry in pending.entries.iter().filter_map(|id| hub.store.entry(id)) {
        let Some(row) = hub.store.bot(&entry.bot_id)?.filter(|b| !b.deleted) else { continue };
        let prompt = crate::chat::prompt::of_entry(hub, &row.config, &entry);
        entry.data["status"] = "queued".into();
        hub.set_entry(&entry.id, &entry.data);
        let lane = Lane::main(&entry.bot_id);
        hub.send_cmd(&row.config.id, Cmd::Send { lane, entry_id: entry.id, text: prompt })?;
    }
    crate::analytics::resend(hub, crate::analytics::Resend::Sent);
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
    let Some(pending) = saved(&hub.store, &target) else { return Ok(()) };
    hub.store.kv_delete(&key(&target))?;
    mark(hub, pending.notice.as_deref(), "cancelled");
    crate::analytics::resend(hub, crate::analytics::Resend::Cancelled);
    if hub.store.bot(&target)?.is_some_and(|row| row.config.is_thread()) && hub.has_actor(&target) {
        hub.send_cmd(&target, Cmd::Stop)?;
    }
    Ok(())
}

/// Notice `id`'s `resend` reads `state` now.
fn mark(hub: &Hub, id: Option<&str>, state: &str) {
    let Some(mut entry) = id.and_then(|id| hub.store.entry(id)) else { return };
    entry.data["resend"]["state"] = state.into();
    hub.set_entry(&entry.id, &entry.data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_turn_is_kept_until_it_goes_out_or_is_cancelled() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        assert_eq!(pending(&store, "b"), None);
        let p = Pending { at: 42, entries: vec!["e1".into()], notice: Some("n".into()) };
        store.kv_set(&key("b"), &serde_json::to_string(&p).expect("json")).expect("saved");
        assert_eq!(pending(&store, "b"), Some(42));
        assert_eq!(saved(&store, "b"), Some(p));
    }
}
