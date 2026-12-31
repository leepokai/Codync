//! A turn every agent of its chain rested for, waiting for the first of them to recover (*Resend when the limit
//! resets*, `Hub::auto_resend`): its messages go out again by themselves at that time, as the notice in the chat says
//! ("Will resend at 3:00 PM", with Cancel). Kept in `kv` (`fallback.resend.<bot>`), so a host restart arms it again;
//! one per chat or thread: a later one takes in the messages of the one before it, and every notice of them follows
//! it. A notice's `resend` ([`Notice`]) says how it stands.
//!
//! The write that keeps a waiting turn also unmarks it as running (`over`, its `Inflight` row): a host that dies
//! before the turn's end is through would otherwise both resume the turn and send its messages again.
//!
//! A turn that failed while the computer was offline waits the same way, for the network instead of a time
//! (`for_network`): it goes out again once the computer is back online (`network::back_online`), from the top of the
//! chain, and the rests the outage left on agents end with it. Its notice says so in its text, with no `resend`.
//!
//! A turn a thread's agent began by itself, about the work it ran in the background, has no message to send again: the
//! host's request to go on with it waits instead (`Turn::own_turn`), posted in the thread once it's due.
//!
//! A sign-in sends a waiting turn at once (`signed_in`) when it needed one: an agent of its chain refused it as signed
//! out, or the user signed in again or gave a key while it waited (`given_keys`), maybe on another account. Finding an
//! agent signed in that was only out of usage (each host start and each re-check does) says nothing new: its turn keeps
//! waiting for the reset.
//!
//! A limit the provider resets early sends the turns that waited for it at once too (`limit_reset`).

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::store::{Lane, Store, now_ms};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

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

/// What goes out again of a turn.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    /// Its messages, as they go out again.
    pub entries: Vec<String>,
    /// For a turn a thread's agent began by itself: the host's request to go on with it (`work::go_on_request`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_turn: Option<Value>,
}

impl Turn {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.own_turn.is_none()
    }
}

/// Why finding a login signed in sends a waiting turn at once.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum SignIn {
    /// It refused the turn as signed out.
    Refused,
    /// The user signed in to it, or gave it a key, while the turn waited.
    Given,
}

/// A turn waiting to go out again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Pending {
    #[serde(flatten)]
    until: Until,
    #[serde(flatten)]
    turn: Turn,
    /// The notices of a wait for a time that say so, whose `resend` follows it.
    notices: Vec<String>,
    /// The logins (`login::of`) that send it as soon as they're found signed in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sign_ins: BTreeMap<String, SignIn>,
    /// When (ms) one of them last refused it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused_at: Option<i64>,
}

impl Pending {
    /// Nothing to send yet, waiting `until`.
    fn new(until: Until) -> Self {
        Self { until, turn: Turn::default(), notices: Vec::new(), sign_ins: BTreeMap::new(), refused_at: None }
    }

    /// `self`, saved now, is the wait `armed` was armed for: a sign-in it learned of since changes nothing about that.
    fn is_wait(&self, armed: &Self) -> bool {
        (self.until, &self.turn, &self.notices) == (armed.until, &armed.turn, &armed.notices)
    }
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

/// Keeps `bot`'s `turn`, which goes out again at `at`, before its notice says so; [`told`] does the rest once the
/// notice is there. A turn still waiting there goes with it, its messages first. `refused`: the logins that refused it
/// as signed out, any of which sends it sooner once signed in.
pub fn hold(
    hub: &Hub,
    bot: &str,
    at: i64,
    turn: Turn,
    refused: impl IntoIterator<Item = String>,
    over: crate::store::Put,
) -> Result<()> {
    keep(hub, bot, Until::Time { at }, turn, refused, over).map(drop)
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
    let gone = Pending { notices: notice.into_iter().collect(), ..Pending::new(Until::Time { at }) };
    mark(hub, &gone, State::Sent);
    Ok(())
}

/// Whether `bot`'s waiting turn was told of since `started` (ms): by the turn that began then, not one before it.
pub fn told_since(store: &Store, bot: &str, started: i64) -> bool {
    let notices = saved(store, bot).map(|pending| pending.notices).unwrap_or_default();
    notices.iter().filter_map(|id| store.entry(id)).any(|notice| notice.created_at >= started)
}

/// `bot`'s `turn`, which failed offline, goes out again once the computer is back online. A turn waiting
/// for a time goes with it.
pub fn for_network(hub: &Arc<Hub>, bot: &str, turn: Turn, over: crate::store::Put) -> Result<()> {
    let pending = keep(hub, bot, Until::Network { since: now_ms() }, turn, None, over)?;
    arm(hub, bot.to_owned(), pending);
    Ok(())
}

/// Saves `bot`'s waiting turn with `turn` added, waiting `until` or for one of the logins that `refused` it, and the row
/// `over` in the same write.
fn keep(
    hub: &Hub,
    bot: &str,
    until: Until,
    turn: Turn,
    refused: impl IntoIterator<Item = String>,
    over: crate::store::Put,
) -> Result<Pending> {
    let mut pending = saved(&hub.store, bot).unwrap_or_else(|| Pending::new(until));
    for login in refused {
        pending.sign_ins.insert(login, SignIn::Refused);
        pending.refused_at = Some(now_ms());
    }
    // Still waiting for the network: the outage began when it was first found.
    if !matches!((pending.until, until), (Until::Network { .. }, Until::Network { .. })) {
        pending.until = until;
    }
    for entry in turn.entries {
        if !pending.turn.entries.contains(&entry) {
            pending.turn.entries.push(entry);
        }
    }
    // One request is enough: it names no work.
    pending.turn.own_turn = pending.turn.own_turn.or(turn.own_turn);
    hub.store.update_entries_kv(&[], &[], &[(key(bot), serde_json::to_string(&pending)?)], &[over])?;
    Ok(pending)
}

/// Every waiting turn, by its bot.
fn waiting(store: &Store) -> impl Iterator<Item = (String, Pending)> + '_ {
    store.kv_prefix(PREFIX).into_iter().filter_map(|k| {
        let bot = k.strip_prefix(PREFIX)?;
        Some((bot.to_owned(), saved(store, bot)?))
    })
}

/// Every waiting turn, armed again (at the host's start). A login that refused one still counts as refused: its own
/// check may say signed in all the same (`backends::note_prompt_refused`), which would send the turn to fail again. One
/// its bot's chain has left since can't send it, so nothing is said of that.
pub fn arm_all(hub: &Arc<Hub>) {
    for (bot, pending) in waiting(&hub.store) {
        let row = hub.store.bot(&bot).ok().flatten();
        let refused_at = pending.refused_at.and_then(|ms| u64::try_from(ms).ok());
        let refused_at =
            refused_at.map_or_else(SystemTime::now, |ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms));
        for login in row.iter().flat_map(|row| super::logins(&row.config)) {
            if pending.sign_ins.get(&login) != Some(&SignIn::Refused) {
                continue;
            }
            if let Some(profile) = super::login::login_profile(&login) {
                codync_agent::backends::note_prompt_refused_at(profile, &[], refused_at);
            } else {
                let backend = super::login::backend_of(&login);
                let env = crate::agent::auth::saved_vars(&hub.store, backend).unwrap_or_default();
                codync_agent::backends::note_prompt_refused_at(backend, &env, refused_at);
            }
        }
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
                tokio::time::sleep(Duration::from_millis(wait)).await;
            }
        }
        let Some(pending) = take(&hub.store, &bot, |now| now.is_wait(&pending)) else { return };
        if let Until::Network { since } = pending.until {
            network_back(&hub, since);
        }
        send_again(&hub, &bot, &pending, crate::analytics::Resend::Sent);
    });
}

/// The network, down since `since`, is back: the rests the outage caused end.
fn network_back(hub: &Hub, since: i64) {
    let mut logins = super::rest::end_outage(&hub.store, since);
    let rests_ended = logins.len();
    logins.dedup();
    for login in &logins {
        super::tell_bots(hub, login);
    }
    crate::analytics::network_wait(hub, crate::analytics::NetworkWait::Resent { rests_ended });
}

fn send_again(hub: &Hub, bot: &str, pending: &Pending, sent: crate::analytics::Resend) {
    if let Err(error) = fire(hub, bot, pending, sent) {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't send a waiting turn again");
    }
}

/// `bot`'s waiting turn, no longer kept, if it is still one `goes` picks: whoever takes it sends it, so two reasons at
/// once (its time and a sign-in) never send it twice.
fn take(store: &Store, bot: &str, goes: impl Fn(&Pending) -> bool) -> Option<Pending> {
    let key = key(bot);
    loop {
        let row = store.kv_get(&key)?;
        let pending = serde_json::from_str(&row).ok().filter(&goes)?;
        match store.kv_take(&key, &row) {
            Ok(true) => return Some(pending),
            // It changed meanwhile: whether it still goes is read again.
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(bot, error = format!("{error:#}"), "couldn't take a waiting turn");
                return None;
            }
        }
    }
}

/// A login (those `is` picks out) is signed in: every turn that needed that (`Pending::sign_ins`) goes out now, since
/// that agent can answer it. One whose bot's chain has left that login keeps waiting, no longer refused by it.
pub fn signed_in(hub: &Hub, is: impl Fn(&str) -> bool + Copy) {
    for (bot, _) in waiting(&hub.store) {
        let Some(row) = hub.store.bot(&bot).ok().flatten() else { continue };
        if !super::uses(&row.config, is) {
            change_sign_ins(&hub.store, &bot, |all| all.retain(|login, why| !is(login) || *why != SignIn::Refused));
            continue;
        }
        let needed = |pending: &Pending| pending.sign_ins.keys().any(|login| is(login));
        let Some(pending) = take(&hub.store, &bot, needed) else { continue };
        let given = pending.sign_ins.iter().any(|(login, why)| is(login) && *why == SignIn::Given);
        // Another account may answer though the last one's limit still rests its login.
        let still_resting = !given && super::first_step(&hub.store, &row.config, now_ms(), |_| false).is_none();
        send_again(hub, &bot, &pending, crate::analytics::Resend::SentOnSignIn { still_resting });
    }
}

/// A usage limit on login `login` was reset early: every turn waiting for a time whose chain can answer again goes out
/// now. How many.
pub fn limit_reset(hub: &Hub, login: &str) -> usize {
    let mut sent = 0;
    for (bot, _) in waiting(&hub.store) {
        let Some(row) = hub.store.bot(&bot).ok().flatten() else { continue };
        if !super::uses(&row.config, |l| l == login)
            || super::first_step(&hub.store, &row.config, now_ms(), |_| false).is_none()
        {
            continue;
        }
        let for_a_time = |pending: &Pending| matches!(pending.until, Until::Time { .. });
        let Some(mut pending) = take(&hub.store, &bot, for_a_time) else { continue };
        // Its notices say when it went out, not the reset it no longer waited for.
        pending.until = Until::Time { at: now_ms() };
        send_again(hub, &bot, &pending, crate::analytics::Resend::SentOnEarlyReset);
        sent += 1;
    }
    sent
}

/// The user signed in to a login (those `is` picks out) again, or gave it a key: a turn waiting on a chain with it goes
/// out once it's found signed in (`signed_in`), whatever it waits for.
pub fn given_keys(hub: &Hub, is: impl Fn(&str) -> bool) {
    for (bot, _) in waiting(&hub.store) {
        let Some(row) = hub.store.bot(&bot).ok().flatten() else { continue };
        let logins: Vec<String> = super::logins(&row.config).filter(|login| is(login)).collect();
        if logins.is_empty() {
            continue;
        }
        change_sign_ins(&hub.store, &bot, |all| {
            all.extend(logins.iter().map(|login| (login.clone(), SignIn::Given)));
        });
    }
}

/// Changes which logins send `bot`'s waiting turn early, if one still waits; what else is written meanwhile stays.
fn change_sign_ins(store: &Store, bot: &str, change: impl Fn(&mut BTreeMap<String, SignIn>)) {
    let key = key(bot);
    let changed = || -> Result<()> {
        while let Some(row) = store.kv_get(&key) {
            let mut pending: Pending = serde_json::from_str(&row)?;
            let before = pending.sign_ins.clone();
            change(&mut pending.sign_ins);
            if pending.sign_ins == before || store.kv_replace(&key, &row, &serde_json::to_string(&pending)?)? {
                break;
            }
        }
        Ok(())
    };
    if let Err(error) = changed() {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't note a sign-in for a waiting turn");
    }
}

/// A turn just taken (`take`) goes out, reported as `sent`: its messages go out again, as they were. A thread whose task
/// ended since has nothing to answer them in: they don't, and the notices say so.
fn fire(hub: &Hub, bot: &str, pending: &Pending, sent: crate::analytics::Resend) -> Result<()> {
    let Some(row) = hub.store.bot(bot)?.filter(|b| !b.deleted) else { return Ok(()) };
    if row.config.is_thread() && crate::chat::work::card_task(&hub.store, &row.config).is_none() {
        mark(hub, pending, State::Cancelled);
        return Ok(());
    }
    mark(hub, pending, State::Sent);
    let request = pending.turn.own_turn.clone();
    let request = request.map(|data| crate::chat::messages::save(hub, &row.config, data)).transpose()?;
    let messages = pending.turn.entries.iter().filter_map(|id| hub.store.entry(id));
    for mut entry in request.into_iter().chain(messages) {
        let prompt = crate::chat::prompt::of_entry(hub, &row.config, &entry);
        entry.data["status"] = "queued".into();
        hub.set_entry(&entry.id, &entry.data);
        let lane = Lane::main(&entry.bot_id);
        hub.send_cmd(&row.config.id, Cmd::Send { lane, entry_id: entry.id, text: prompt })?;
    }
    if matches!(pending.until, Until::Time { .. }) {
        crate::analytics::resend(hub, sent);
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
        hub.stop_bot(&target)?;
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
/// out again, nor does the host's request to go on with a turn the agent began by itself, which came after them; a turn
/// left with nothing to send, or (waiting for a time) none of its notices, doesn't wait any more.
pub fn withdraw(hub: &Arc<Hub>, bot: &str, gone: &HashSet<&str>) -> Result<()> {
    let Some(mut pending) = saved(&hub.store, bot) else { return Ok(()) };
    let before = pending.turn.entries.len();
    pending.turn.entries.retain(|e| !gone.contains(e.as_str()));
    let own = pending.turn.own_turn.take().is_some();
    if pending.turn.entries.len() == before && !own {
        return Ok(());
    }
    pending.notices.retain(|n| !gone.contains(n.as_str()));
    // With no message left, or no notice left to tell of a wait for a time (and offer Cancel), nothing waits any
    // more. A wait for the network has no notice of its own.
    let untold = matches!(pending.until, Until::Time { .. }) && pending.notices.is_empty();
    if pending.turn.is_empty() || untold {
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
        let turn = Turn { entries: vec!["e1".into()], own_turn: None };
        let p = Pending { turn, notices: vec!["n".into()], ..Pending::new(Until::Time { at: 42 }) };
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
        assert!(older.sign_ins.is_empty(), "and one saved before it kept who refused it");
    }

    /// Bot `b` on Codex alone, its turn waiting an hour for a limit; `refused`: Codex refused it as signed out.
    fn limited(refused: bool) -> Arc<Hub> {
        let hub = crate::chat::calls::context::tests::hub();
        let mut cfg = crate::chat::calls::context::tests::bot("b", "B", "/nowhere");
        cfg.backend = "codex".into();
        hub.store.save_bot(&cfg).expect("saved");
        let sign_ins = refused.then(|| ("codex".to_owned(), SignIn::Refused)).into_iter().collect();
        let turn = Turn { entries: vec!["e1".into()], own_turn: None };
        let pending = Pending { turn, sign_ins, ..Pending::new(Until::Time { at: now_ms() + 3_600_000 }) };
        hub.store.kv_set_json(&key("b"), &pending).expect("saved");
        hub
    }

    #[test]
    fn finding_an_agent_signed_in_sends_only_a_turn_that_needed_the_sign_in() {
        let look = |hub: &Hub| super::super::signed_in(hub, "codex", None);
        let hub = limited(false);
        look(&hub);
        assert!(waits(&hub.store, "b"), "it waits for a limit alone");
        let hub = limited(true);
        look(&hub);
        assert!(!waits(&hub.store, "b"), "it was refused as signed out");
    }

    /// Whether login profile `profile`'s own check, which says signed in, reads signed out over a refused prompt.
    async fn reads_refused(profile: &str) -> bool {
        codync_agent::backends::apply_prompt_refusal(profile, Some(true), &[]).await == Some(false)
    }

    #[tokio::test]
    async fn a_login_the_chain_left_is_not_refused_again_by_a_restart() {
        let hub = limited(false);
        let mut waits_on = saved(&hub.store, "b").expect("it waits");
        for login in ["codex#profile-kept-1682", "codex#profile-left-1682"] {
            waits_on.sign_ins.insert(login.to_owned(), SignIn::Refused);
        }
        hub.store.kv_set_json(&key("b"), &waits_on).expect("saved");
        let on = |profile: &str| {
            let mut cfg = hub.store.bot("b").expect("read").expect("a bot").config;
            cfg.login_profile = Some(profile.to_owned());
            hub.store.save_bot(&cfg).expect("saved");
        };
        on("kept-1682");
        arm_all(&hub);
        assert!(reads_refused("kept-1682").await, "the chain still uses it");
        assert!(!reads_refused("left-1682").await, "the chain left it");

        // Signed in to while the chain was without it, then back in the chain.
        super::super::signed_in(&hub, "codex", Some("left-1682"));
        assert!(waits(&hub.store, "b"), "a login the chain left doesn't send its turn");
        on("left-1682");
        arm_all(&hub);
        assert!(!reads_refused("left-1682").await, "it was found signed in since");
    }

    #[test]
    fn signing_in_again_sends_a_turn_that_waits_for_a_limit_once_its_seen_signed_in() {
        let hub = limited(false);
        super::super::given_keys(&hub, "codex", Some("a1"));
        super::super::signed_in(&hub, "codex", None);
        assert!(waits(&hub.store, "b"), "another login of Codex was signed in");
        super::super::given_keys(&hub, "codex", None);
        assert!(waits(&hub.store, "b"), "not known to be signed in yet");
        super::super::signed_in(&hub, "codex", None);
        assert!(!waits(&hub.store, "b"), "maybe on another account, which has usage left");
    }

    #[test]
    fn a_waiting_turn_is_taken_once_and_a_sign_in_noted_since_leaves_its_time() {
        let hub = limited(false);
        let armed = saved(&hub.store, "b").expect("it waits");
        super::super::given_keys(&hub, "codex", None);
        let taken = take(&hub.store, "b", |now| now.is_wait(&armed));
        assert!(taken.is_some(), "its timer still sends it");
        assert_eq!(take(&hub.store, "b", |_| true), None, "never twice");
    }
}
