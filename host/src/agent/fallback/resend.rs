//! A turn every agent of its chain rested for, waiting for the first of them to recover (*Resend when the limit
//! resets*, `Hub::auto_resend`): its messages go out again by themselves at that time, as the notice in the chat says
//! ("Will resend at 3:00 PM", with Cancel). Kept in `kv` (`fallback.resend.<bot>`), so a host restart arms it again;
//! one per chat or thread: a later one takes in the messages of the one before it, and every notice of them follows
//! it. A notice's `resend` ([`Notice`]) says how it stands.
//!
//! The write that keeps a waiting turn also unmarks it as running (`over`, its `turn.inflight` row): a host that dies
//! before the turn's end is through would otherwise both resume the turn and send its messages again.
//!
//! A turn that failed while the computer was offline waits the same way, for the network instead of a time
//! (`for_network`): it goes out again once the computer is back online (`network::back_online`), from the top of the
//! chain, and the rests the outage left on agents end with it. Its notice says so in its text, with no `resend`.
//!
//! A sign-in to an agent of the chain sends a waiting turn at once (`signed_in`): that agent can answer it now.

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

/// What a waiting turn waits for.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(untagged)]
enum Until {
    /// The network to come back, down since `since` (ms).
    Network { since: i64 },
    /// `at` (ms): the earliest rest of its chain ends.
    Time { at: i64 },
}

/// A turn waiting to go out again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Pending {
    #[serde(flatten)]
    until: Until,
    /// Its messages, as they go out again.
    entries: Vec<String>,
    /// The notices of a wait for a time that say so, whose `resend` follows it.
    notices: Vec<String>,
}

/// When bot (or thread) `bot`'s turn goes out again, while one waits for a time (not for the network).
pub fn pending(store: &Store, bot: &str) -> Option<i64> {
    match saved(store, bot)?.until {
        Until::Time { at } => Some(at),
        Until::Network { .. } => None,
    }
}

/// Whether bot (or thread) `bot` has a turn waiting to go out again, for a time or for the network.
pub fn waits(store: &Store, bot: &str) -> bool {
    saved(store, bot).is_some()
}

fn saved(store: &Store, bot: &str) -> Option<Pending> {
    store.kv_get_json(&key(bot))
}

/// Keeps `bot`'s turn of `entries`, which goes out again at `at`, before its notice says so; [`told`] does the rest
/// once the notice is there. A turn still waiting there goes with it, its messages first.
pub fn hold(hub: &Hub, bot: &str, at: i64, entries: Vec<String>, over: (String, String)) -> Result<()> {
    keep(hub, bot, Until::Time { at }, entries, over).map(drop)
}

/// `notice` tells of `bot`'s turn kept by [`hold`], which goes out at `at`. One a sign-in sent since stays sent: its
/// wait is never made again.
pub fn told(hub: &Arc<Hub>, bot: &str, at: i64, notice: Option<String>) -> Result<()> {
    let key = key(bot);
    while let Some(row) = hub.store.kv_get(&key) {
        let mut pending: Pending = serde_json::from_str(&row)?;
        pending.notices.extend(notice.clone());
        if hub.store.kv_replace(&key, &row, &serde_json::to_string(&pending)?)? {
            mark(hub, &pending, State::Pending);
            arm(hub, bot.to_owned(), pending);
            return Ok(());
        }
    }
    let gone = Pending { until: Until::Time { at }, entries: Vec::new(), notices: notice.into_iter().collect() };
    mark(hub, &gone, State::Sent);
    Ok(())
}

/// Whether `bot`'s waiting turn was told of since `started` (ms): by the turn that began then, not one before it.
pub fn told_since(store: &Store, bot: &str, started: i64) -> bool {
    let notices = saved(store, bot).map(|pending| pending.notices).unwrap_or_default();
    notices.iter().filter_map(|id| store.entry(id)).any(|notice| notice.created_at >= started)
}

/// `bot`'s turn of `entries`, which failed offline, goes out again once the computer is back online. A turn waiting
/// for a time goes with it.
pub fn for_network(hub: &Arc<Hub>, bot: &str, entries: Vec<String>, over: (String, String)) -> Result<()> {
    let pending = keep(hub, bot, Until::Network { since: now_ms() }, entries, over)?;
    arm(hub, bot.to_owned(), pending);
    Ok(())
}

/// Saves `bot`'s waiting turn with `entries` added, waiting `until`, and the row `over` in the same write.
fn keep(hub: &Hub, bot: &str, until: Until, entries: Vec<String>, over: (String, String)) -> Result<Pending> {
    let mut pending = saved(&hub.store, bot).unwrap_or(Pending { until, entries: Vec::new(), notices: Vec::new() });
    // Still waiting for the network: the outage began when it was first found.
    if !matches!((pending.until, until), (Until::Network { .. }, Until::Network { .. })) {
        pending.until = until;
    }
    for entry in entries {
        if !pending.entries.contains(&entry) {
            pending.entries.push(entry);
        }
    }
    hub.store.update_entries_kv(&[], &[], &[(key(bot), serde_json::to_string(&pending)?), over])?;
    Ok(pending)
}

/// Every waiting turn, by its bot.
fn waiting(store: &Store) -> impl Iterator<Item = (String, Pending)> + '_ {
    store.kv_prefix(PREFIX).into_iter().filter_map(|k| {
        let bot = k.strip_prefix(PREFIX)?;
        Some((bot.to_owned(), saved(store, bot)?))
    })
}

/// Every waiting turn, armed again (at the host's start).
pub fn arm_all(hub: &Arc<Hub>) {
    for (bot, pending) in waiting(&hub.store) {
        arm(hub, bot, pending);
    }
}

/// Sends `bot`'s turn again when it's due, unless it was cancelled, replaced or sent by then.
fn arm(hub: &Arc<Hub>, bot: String, pending: Pending) {
    let hub = Arc::clone(hub);
    tokio::spawn(async move {
        match pending.until {
            Until::Network { .. } => super::network::back_online().await,
            Until::Time { at } => {
                let wait = u64::try_from(at - now_ms()).unwrap_or(0);
                tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            }
        }
        if saved(&hub.store, &bot).as_ref() != Some(&pending) {
            return;
        }
        if let Until::Network { since } = pending.until {
            network_back(&hub, since);
        }
        send_again(&hub, &bot, &pending);
    });
}

/// The network, down since `since`, is back: the rests the outage caused end.
fn network_back(hub: &Hub, since: i64) {
    let ended = super::rest::end_outage(&hub.store, since);
    for login in &ended {
        super::tell_bots(hub, login);
    }
    crate::analytics::network_wait(hub, crate::analytics::NetworkWait::Resent { rests_ended: ended.len() });
}

fn send_again(hub: &Hub, bot: &str, pending: &Pending) {
    if let Err(error) = fire(hub, bot, pending) {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't send a waiting turn again");
    }
}

/// A login (those `is` picks out) was signed in: every turn waiting on a chain with it goes out now, since that agent
/// can answer it.
pub fn signed_in(hub: &Hub, is: impl Fn(&str) -> bool + Copy) {
    for (bot, pending) in waiting(&hub.store) {
        if hub.store.bot(&bot).ok().flatten().is_some_and(|row| super::uses(&row.config, is)) {
            send_again(hub, &bot, &pending);
        }
    }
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
    if matches!(pending.until, Until::Time { .. }) {
        crate::analytics::resend(hub, crate::analytics::Resend::Sent);
    }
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
    match pending.until {
        Until::Network { .. } => crate::analytics::network_wait(hub, crate::analytics::NetworkWait::Cancelled),
        Until::Time { .. } => crate::analytics::resend(hub, crate::analytics::Resend::Cancelled),
    }
    Ok(true)
}

/// The user rewound bot (or thread) `bot`'s chat and took back `gone`: those messages of its waiting turn never go
/// out again; a turn left with none of its messages, or (waiting for a time) none of its notices, doesn't wait any more.
pub fn withdraw(hub: &Arc<Hub>, bot: &str, gone: &HashSet<&str>) -> Result<()> {
    let Some(mut pending) = saved(&hub.store, bot) else { return Ok(()) };
    let before = pending.entries.len();
    pending.entries.retain(|e| !gone.contains(e.as_str()));
    if pending.entries.len() == before {
        return Ok(());
    }
    pending.notices.retain(|n| !gone.contains(n.as_str()));
    // With no message left, or no notice left to tell of a wait for a time (and offer Cancel), nothing waits any
    // more. A wait for the network has no notice of its own.
    let untold = matches!(pending.until, Until::Time { .. }) && pending.notices.is_empty();
    if pending.entries.is_empty() || untold {
        return let_go(hub, bot).map(drop);
    }
    hub.store.kv_set_json(&key(bot), &pending)?;
    // The timer armed before sees a different turn saved and lets this one go out instead.
    arm(hub, bot.to_owned(), pending);
    Ok(())
}

/// Every notice of `pending` reads `state` now, at its time; one of a wait for a time that a wait for the network took
/// in keeps the time it said.
fn mark(hub: &Hub, pending: &Pending, state: State) {
    for mut entry in pending.notices.iter().filter_map(|id| hub.store.entry(id)) {
        match pending.until {
            Until::Time { at } => entry.data["resend"] = serde_json::json!(Notice { at, state }),
            Until::Network { .. } => entry.data["resend"]["state"] = serde_json::json!(state),
        }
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
        let p = Pending { until: Until::Time { at: 42 }, entries: vec!["e1".into()], notices: vec!["n".into()] };
        store.kv_set_json(&key("b"), &p).expect("saved");
        assert_eq!(pending(&store, "b"), Some(42));
        assert_eq!(saved(&store, "b").as_ref(), Some(&p));
        let notice = serde_json::json!(Notice { at: 42, state: State::Pending });
        assert_eq!(notice, serde_json::json!({"at": 42, "state": "pending"}));
        let offline = Pending { until: Until::Network { since: 42 }, ..p };
        store.kv_set_json(&key("b"), &offline).expect("saved");
        assert_eq!(saved(&store, "b").as_ref(), Some(&offline));
        assert_eq!(pending(&store, "b"), None, "a wait for the network has no time to show");
        let older: Pending =
            serde_json::from_value(serde_json::json!({"at": 7, "entries": [], "notices": []})).unwrap();
        assert_eq!(older.until, Until::Time { at: 7 }, "a row saved before waits for the network still reads");
    }

    #[tokio::test]
    async fn a_turn_a_sign_in_sent_before_its_notice_showed_doesnt_wait_again() {
        let hub = crate::chat::calls::context::tests::hub();
        let notice = || {
            let data = serde_json::json!({"text": "out of usage"});
            let entry = hub.add_entry(&Lane::main("b"), crate::store::EntryKind::Notice, 1, &data);
            entry.expect("a notice").id
        };
        let state = |id: &str| hub.store.entry(id).expect("kept").data["resend"]["state"].clone();
        let at = now_ms() + 3_600_000;
        let hold = || hold(&hub, "b", at, vec!["e1".into()], ("turn.inflight.b".into(), String::new()));

        hold().expect("held");
        let pending = saved(&hub.store, "b").expect("it waits");
        fire(&hub, "b", &pending).expect("sent");
        let late = notice();
        told(&hub, "b", at, Some(late.clone())).expect("told");
        assert!(!waits(&hub.store, "b"), "its messages went out already");
        assert_eq!(state(&late), "sent");

        hold().expect("held");
        let started = now_ms();
        let waiting = notice();
        told(&hub, "b", at, Some(waiting.clone())).expect("told");
        assert!(waits(&hub.store, "b"));
        assert_eq!(state(&waiting), "pending");
        assert!(told_since(&hub.store, "b", started), "the turn that waits");
        let after = hub.store.entry(&waiting).expect("kept").created_at + 1;
        assert!(!told_since(&hub.store, "b", after), "a later turn, running while that one waits");
    }
}
