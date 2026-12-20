//! The user's messages in a chat: typed (`send`) or relayed from a voice call (`chat::calls`).

use crate::agent::bot::Cmd;
use crate::analytics;
use crate::analytics::errors::host_error;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, Lane};
use anyhow::{Context, Result};
use serde_json::Value;
use std::borrow::Borrow;
use std::collections::HashMap;
use std::sync::Arc;

/// Posts `data` (the message's text and what it carries) as the user's newest message in `cfg`'s chat and hands it
/// on: to the bot's agent, or to a group's members.
pub fn post(hub: &Arc<Hub>, cfg: &BotConfig, data: Value) -> Result<Entry> {
    let (e, added) = save_once(hub, cfg, data)?;
    if added {
        hand_on(hub, cfg, &e)?;
    }
    Ok(e)
}

/// [`post`]'s first half, `data` saved as the user's newest message in `cfg`'s chat: for a caller to whom a message
/// that was never saved differs from one that was saved and not taken.
pub fn save(hub: &Hub, cfg: &BotConfig, data: Value) -> Result<Entry> {
    save_once(hub, cfg, data).map(|(entry, _)| entry)
}

pub(super) fn save_once(hub: &Hub, cfg: &BotConfig, mut data: Value) -> Result<(Entry, bool)> {
    // `/side` is answered by a throwaway agent, not a turn of the bot's own: it isn't queued behind one. Only the
    // user's own typing in a bot's or group's chat: what the host, a call or a card passes on (`from`) and a thread's
    // messages (its brief, words that reopen it) are never a command.
    let typed = data["from"].is_null() && !cfg.is_thread();
    if typed && data["text"].as_str().and_then(crate::chat::side::parse).is_some() {
        data["side"] = true.into();
    }
    // `/plan <topic>` opens a plan thread (`chat::work::plan`): like `/side`, never a turn of the bot's own.
    if typed && !cfg.is_group() && data["text"].as_str().and_then(crate::chat::work::plan::parse).is_some() {
        data["plan"] = true.into();
    }
    let aside = data["side"] == true || data["plan"] == true;
    // A group has no agent of its own to queue behind: its message is simply sent.
    data["status"] = (if cfg.is_group() || aside { "sent" } else { "queued" }).into();
    // An aside takes the turn the chat is on: a new one would read as the running turn to every client.
    let turn = if aside { hub.store.live_turn(&cfg.id) } else { hub.store.max_turn(&cfg.id) + 1 };
    let received_since = data["mcp"].is_object().then(|| crate::store::now_ms() - crate::chat::work::external::KEPT_MS);
    let (entry, added) =
        hub.add_user_entry(&Lane::main(&cfg.id), turn, &data, received_since).context("couldn't save the message")?;
    // Before the turn starts, so its reply lands unread. Not a thread's: a message to one is posted under its box's
    // lock, which marking it seen takes (`work::mark_seen`); the app showing the thread marks it.
    if added
        && !cfg.is_thread()
        && let Err(error) = hub.mark_read(&cfg.id)
    {
        tracing::warn!(error = format!("{error:#}"), bot = %cfg.id, "couldn't mark bot read after send");
    }
    Ok((entry, added))
}

/// [`post`]'s second half: the saved message `e` goes to the bot's agent, or to a group's members.
pub fn hand_on(hub: &Arc<Hub>, cfg: &BotConfig, e: &Entry) -> Result<()> {
    hand_on_when(hub, cfg, e, None)
}

pub(super) fn hand_on_when(
    hub: &Arc<Hub>,
    cfg: &BotConfig,
    e: &Entry,
    ready: Option<tokio::sync::oneshot::Receiver<()>>,
) -> Result<()> {
    // `/side <question>`: answered off to the side, never as a turn the bot's queue has to run.
    if e.data["side"] == true {
        crate::chat::side::handle(hub, cfg, e);
        return Ok(());
    }
    if e.data["plan"] == true {
        crate::chat::work::plan::handle_command(hub, cfg, e);
        return Ok(());
    }
    report_skills(hub, cfg, e);
    let lane = Lane::main(&cfg.id);
    if cfg.is_group() {
        // Each member reads it in its room prompt (`chat::group`).
        crate::chat::group::start(hub, cfg, lane);
    } else {
        // `/skill …` reaches the agent as "read this skill first"; the chat keeps what was typed.
        let prompt = crate::chat::prompt::of_entry(hub, cfg, e);
        let entry_id = e.id.clone();
        let cmd = match ready {
            Some(ready) => Cmd::SendWhen { lane, entry_id, text: prompt, ready },
            None => Cmd::Send { lane, entry_id, text: prompt },
        };
        hub.send_cmd(&cfg.id, cmd)?;
    }
    Ok(())
}

/// At host start, before any actor runs or work is restored: the user's messages the last host left queued behind a
/// turn. Read this early so a message this host posts and queues itself as it starts (a waiting task's opening
/// message) isn't handed on a second time by [`hand_on_queued`].
pub fn left_queued(hub: &Hub) -> Vec<Entry> {
    let mut queued = hub.store.queued_at_start().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the queued messages");
        Vec::new()
    });
    match hub.store.pending_plan_feedback() {
        Ok(feedback) => queued.extend(feedback),
        Err(error) => host_error!(hub, "couldn't recover plan feedback", error: &error),
    }
    queued.sort_unstable_by_key(|e| e.seq);
    queued
}

/// At host start, once the bots' actors run: the messages [`left_queued`] read go to their bots again, oldest first,
/// each behind what its bot takes over or resumes. Plan feedback has its own handoff. A message with no chat left to
/// run in is marked failed.
pub fn hand_on_queued(hub: &Arc<Hub>, queued: impl IntoIterator<Item = impl Borrow<Entry>>) {
    let queued: Vec<_> = queued.into_iter().collect();
    let queued = queued.iter().map(Borrow::<Entry>::borrow);
    let mut feedback_by_thread = HashMap::<&str, Vec<&Entry>>::new();
    for entry in queued.clone().filter(|e| e.pending_plan_feedback().is_some()) {
        feedback_by_thread.entry(&entry.bot_id).or_default().push(entry);
    }
    for e in queued {
        if e.is_plan_feedback() {
            crate::chat::work::restore_plan_feedback(hub, e);
            continue;
        }
        let mut outcome = hand_on_again(hub, e);
        if matches!(outcome, analytics::QueuedRestore::TaskEnded)
            && feedback_by_thread.get(e.bot_id.as_str()).is_some_and(|feedback| {
                feedback.iter().any(|later| later.seq > e.seq && crate::chat::work::reopen_plan_for_queue(hub, later))
            })
        {
            outcome = match hand_on_again(hub, e) {
                analytics::QueuedRestore::Sent => analytics::QueuedRestore::PlanOrderRecovered,
                failed => failed,
            };
        }
        if !matches!(outcome, analytics::QueuedRestore::Sent | analytics::QueuedRestore::PlanOrderRecovered) {
            let mut data = e.data.clone();
            data["status"] = "failed".into();
            hub.set_entry(&e.id, &data);
        }
        analytics::queued_message_restored(hub, outcome);
    }
}

/// [`hand_on_queued`] for one ordinary message.
fn hand_on_again(hub: &Arc<Hub>, e: &Entry) -> analytics::QueuedRestore {
    let Some(cfg) = hub.store.bot(&e.bot_id).ok().flatten().filter(|row| !row.deleted).map(|row| row.config) else {
        return analytics::QueuedRestore::NoBot;
    };
    if cfg.is_thread()
        && crate::chat::work::card_task(&hub.store, &cfg).is_none()
        && !crate::chat::work::reopen_approved_plan_for_queue(hub, &cfg)
    {
        return analytics::QueuedRestore::TaskEnded;
    }
    let prompt = crate::chat::prompt::of_entry(hub, &cfg, e);
    let sent = hub.send_cmd(&cfg.id, Cmd::Send { lane: Lane::main(&cfg.id), entry_id: e.id.clone(), text: prompt });
    match sent {
        Ok(()) => analytics::QueuedRestore::Sent,
        Err(error) => {
            tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't hand on a queued message");
            analytics::QueuedRestore::NoBot
        }
    }
}

/// `skill_command_sent` for a user's message that names skills the bot (a group: any of its members) has on, or its
/// agent's own skills later in the text (a warning too when one's file is gone).
fn report_skills(hub: &Hub, cfg: &BotConfig, e: &Entry) {
    if e.data["from"] == "host" {
        return;
    }
    let text = e.data["text"].as_str().unwrap_or_default();
    if !cfg.is_group() && crate::agent::bot::opens_with_unlisted_skill(hub, cfg, text) {
        let agent = hub.running_agent(cfg);
        tracing::warn!(bot = %cfg.id, agent, "the agent didn't list the skill a message opens with; sent as text");
        analytics::agent_skill_unlisted(hub, &agent);
    }
    let (enabled, agent) = if cfg.is_group() {
        (crate::chat::group::members_skills(hub, cfg), crate::agent::bot::NamedSkills::default())
    } else {
        (cfg.skills.clone(), crate::agent::bot::agent_skills(hub, cfg, text))
    };
    let skills = crate::market::Askable { enabled: &enabled, agent: &agent.found };
    let Some(asked) = crate::market::asked_skills(skills, &agent.gone, text, crate::market::Words::of(&e.data)) else {
        return;
    };
    if asked.agent_skills_missing > 0 {
        tracing::warn!(bot = %cfg.id, missing = asked.agent_skills_missing, "the agent's skill files are gone; sent as text");
    }
    analytics::skill_command_sent(hub, asked);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::remote::identity::Identity;
    use crate::store::{EntryKind, Store};
    use serde_json::json;
    use std::sync::Barrier;

    /// A message left queued whose chat can't take it any more (its bot gone, a thread whose task ended, a bot whose
    /// actor doesn't run) doesn't wait for ever: it reads failed, as every queued message did after a restart.
    #[test]
    fn a_queued_message_with_no_chat_to_run_in_fails_at_host_start() {
        let hub = hub();
        let owner = bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&owner).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..owner };
        hub.store.save_bot(&thread).expect("saved");
        let queued = |chat: &str| {
            let data = json!({"text": "later", "status": "queued"});
            hub.add_entry(&Lane::main(chat), EntryKind::User, 1, &data).expect("added").id
        };
        let ids = [queued("gone"), queued("thread-1"), queued("b1")];

        hand_on_queued(&hub, left_queued(&hub).iter());
        for id in &ids {
            assert_eq!(hub.store.entry(id).expect("still there").data["status"], "failed", "{id}");
        }
        assert!(hub.store.queued_at_start().expect("read").is_empty());
    }

    /// A message this host posts and queues as it starts (a waiting task's opening message, already sent to its actor)
    /// isn't in what the last host left, so it isn't handed on, and run, a second time.
    #[test]
    fn a_message_queued_after_the_start_snapshot_isnt_handed_on_again() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let left = left_queued(&hub);
        let data = json!({"text": "opening", "status": "queued"});
        let id = hub.add_entry(&Lane::main("b1"), EntryKind::User, 1, &data).expect("added").id;

        hand_on_queued(&hub, left.iter());
        assert_eq!(hub.store.entry(&id).expect("still there").data["status"], "queued");
    }
    #[tokio::test]
    async fn sends_that_both_missed_the_nonce_check_post_once() {
        let dir = std::env::temp_dir().join(format!("codync-send-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Hub::new(
            Store::open(std::path::Path::new(":memory:")).unwrap(),
            "test".into(),
            Identity::load_or_create(&dir).unwrap(),
            "token".into(),
            0,
        );
        std::fs::remove_dir_all(dir).unwrap();
        let bot = |id: &str| {
            let cfg =
                serde_json::from_value(json!({"id": id, "name": id, "cwd": "/tmp", "backend": "custom"})).unwrap();
            hub.store.save_bot(&cfg).unwrap();
            cfg
        };
        let a = bot("a");
        let b = bot("b");
        let mut actor = hub.attach_bot_for_test("a");
        let mut other_actor = hub.attach_bot_for_test("b");
        let mut events = hub.events.subscribe();
        let both_checked = Barrier::new(2);
        let send =
            |cfg: &BotConfig, nonce: &str| post(&hub, cfg, json!({"text": "hello", "clientNonce": nonce})).unwrap();
        let attempt = || {
            let previous = hub.store.find_by_nonce("a", "same");
            both_checked.wait();
            assert!(previous.is_none());
            send(&a, "same")
        };
        let (first, duplicate) = std::thread::scope(|scope| {
            let first = scope.spawn(attempt);
            let duplicate = attempt();
            (first.join().unwrap(), duplicate)
        });
        assert_eq!(first.id, duplicate.id);
        let different = send(&a, "unique");
        let other = send(&b, "same");
        let empty = send(&a, "");
        let also_empty = send(&a, "");
        assert_ne!(empty.id, also_empty.id);
        assert_ne!(first.id, other.id);

        let main = [&first.id, &different.id, &empty.id, &also_empty.id];
        let stored = hub.store.history("a", i64::MAX, 10).unwrap();
        assert!(stored.iter().map(|e| &e.id).eq(main));
        let broadcasts = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|v| v["type"] == "entry")
            .map(|v| v["entry"]["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert!(broadcasts.iter().eq([&first.id, &different.id, &other.id, &empty.id, &also_empty.id]));
        let delivered = std::iter::from_fn(|| actor.try_recv().ok()).filter_map(|cmd| match cmd {
            Cmd::Send { entry_id, .. } => Some(entry_id),
            _ => None,
        });
        assert!(delivered.eq(main.into_iter().cloned()));
        assert!(matches!(other_actor.try_recv().unwrap(), Cmd::Send { entry_id, .. } if entry_id == other.id));
        assert!(other_actor.try_recv().is_err());
        let legacy = hub
            .store
            .insert_entry(&Lane::main("b"), EntryKind::User, 2, &json!({"text": "before", "clientNonce": "legacy"}))
            .unwrap();
        assert_eq!(send(&b, "legacy").id, legacy.id);
        assert!(other_actor.try_recv().is_err());
    }
}
