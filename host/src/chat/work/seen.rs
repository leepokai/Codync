//! What the user has seen of the threads they started: each one's dot (`work[].dot`,
//! [notification dots](../../../../docs/design/notification-dots.md)). Only a thread the user started notifies; one
//! a bot started (its `add_task`, a routine's run, another bot's request) shows its status mark and nothing else.
//!
//! A thread's messages are read up to its thread bot's `read_rev`, as a chat's are (`Store::badge`); how it ended is
//! seen once the user looks after it ended (`Task::read_at`). Both move only on `markRead` with the thread's id, from
//! any device, so seen on one is seen on all.

use super::tasks::{self, Status, Task};
use crate::analytics::Event;
use crate::hub::{Dot, Hub};
use crate::store::{BotConfig, Store, now_ms};
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// The first start of a host with dots (`{rev, at}`): what came before counts as seen, so an upgrade lights up no
/// thread that ended or spoke before it.
const SINCE: &str = "dots.since";

#[derive(Serialize, Deserialize, Clone, Copy)]
pub(super) struct Since {
    rev: i64,
    at: i64,
}

/// When dots began; read once per pass over a bot's tasks and handed to [`dot`].
pub(super) fn since(store: &Store) -> Since {
    if let Some(since) = store.kv_get(SINCE).and_then(|v| serde_json::from_str(&v).ok()) {
        return since;
    }
    let since = Since { rev: store.current_rev(), at: now_ms() };
    let saved = serde_json::to_string(&since).map_err(anyhow::Error::from).and_then(|v| store.kv_set(SINCE, &v));
    if let Err(error) = saved {
        tracing::warn!(error = format!("{error:#}"), "couldn't save when thread dots began");
    }
    since
}

/// `task`'s dot as it reads now (`status`: with its thread's card), when the user started it: amber while it needs
/// them, red when it failed or was stopped since they last looked, white when it isn't working and its thread said
/// something since or it finished since (a working thread's row shows its spinner, so it waits for the end to go
/// white). None for a thread a bot started.
pub(super) fn dot(store: &Store, since: Since, task: &Task, status: Status) -> Option<Dot> {
    if !task.source.is_user() || status == Status::Working {
        return None;
    }
    if status == Status::NeedsYou {
        return Some(Dot::NeedsYou);
    }
    let looked = task.read_at.unwrap_or(0).max(since.at);
    let ended_since = task.ended_at.is_some_and(|at| at > looked);
    if matches!(status, Status::Failed | Status::Stopped) && ended_since {
        return Some(Dot::Failed);
    }
    let said = task.thread.as_deref().is_some_and(|thread| {
        let read_rev = store.bot(thread).ok().flatten().map_or(0, |row| row.read_rev).max(since.rev);
        store.badge(thread, read_rev).unseen() > 0
    });
    (said || (status == Status::Done && ended_since)).then_some(Dot::Unread)
}

/// Whether `task` is a thread the user started, on thread `thread`.
fn is_users(task: &Task, thread: &str) -> bool {
    task.source.is_user() && task.thread.as_deref() == Some(thread)
}

/// Whether `thread` is a box thread the user started: only those alert anyone. A thread a bot started stays quiet;
/// its cards are in its bot's chat, which alerts for them.
pub fn user_started(store: &Store, thread: &BotConfig) -> bool {
    let Some(bot) = thread.thread_of.as_deref().filter(|_| thread.in_box()) else { return false };
    tasks::load(store, bot).iter().any(|task| is_users(task, &thread.id))
}

/// Where an alert about a card thread `thread` posted in `chat` takes the user: the thread, when they started it
/// (its page shows the card, and one without a bot has no chat to open), else the bot's chat the card is in.
pub fn card_alert_target(store: &Store, thread: &BotConfig, chat: BotConfig) -> BotConfig {
    if user_started(store, thread) { thread.clone() } else { chat }
}

/// The user looked at thread `thread` (`markRead` with its id): its red or white dot goes, on every device. A card
/// still waiting keeps it amber; nothing new is a no-op, so clients may call it whenever the thread is on screen.
pub fn mark_seen(hub: &Hub, thread: &str) -> Result<()> {
    let Some(bot) = hub.store.bot(thread)?.and_then(|row| row.config.thread_of) else {
        return Ok(()); // gone, or parked with the older threads: nothing of it shows a dot
    };
    let tasks = tasks::load(&hub.store, &bot);
    let since = since(&hub.store);
    let dots =
        tasks.iter().filter(|task| is_users(task, thread)).filter_map(|task| dot(&hub.store, since, task, task.status));
    let Some(was) = dots.into_iter().find(|dot| dot.clears_on_open()) else {
        return Ok(());
    };
    hub.store.mark_read(thread)?;
    let now = now_ms();
    tasks::change(hub, &bot, |tasks| {
        for task in tasks.iter_mut().filter(|task| is_users(task, thread)) {
            task.read_at = Some(now);
        }
        Ok(())
    })?;
    hub.emit_bot(&bot);
    let properties = serde_json::json!({"dot": was});
    crate::analytics::capture(hub, Event::ThreadSeen, properties.as_object().cloned().unwrap_or_default());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{card_alert_target, dot, mark_seen, user_started};
    use crate::chat::work::tasks::{self, Status};
    use crate::hub::{Dot, Hub};
    use crate::remote::identity::Identity;
    use crate::remote::push::{self, AlertKind, AlertSource};
    use crate::store::{BotConfig, EntryKind, Lane, Store};
    use serde_json::{Value, json};

    fn hub() -> (std::sync::Arc<Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-seen-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);
        (hub, dir)
    }

    fn config(v: &Value) -> BotConfig {
        serde_json::from_value(v.clone()).unwrap()
    }

    /// Builder, bot `b`.
    fn builder() -> Value {
        json!({"id": "b", "name": "Builder", "backend": "fixture", "cwd": "/tmp"})
    }

    /// Bot `bot` (`b`) with thread `thread` made as a task's is (`as_side`: its own alerts off), on task `t1`,
    /// `status` and started by `source` (none: the bot's `add_task`), ended a second ago (after dots began) unless it
    /// is still live.
    fn on_thread(hub: &Hub, bot: &Value, thread: &str, status: &str, source: Option<Value>) -> BotConfig {
        let bot = config(bot);
        hub.store.save_bot(&bot).unwrap();
        let thread = super::super::as_side(&bot, bot.clone(), thread.into(), 0);
        hub.store.save_bot(&thread).unwrap();
        // Dots began before it ended.
        hub.store.kv_set(super::SINCE, &json!({"rev": 0, "at": 0}).to_string()).unwrap();
        let mut task = json!({"id": "t1", "title": "Ship", "brief": "x", "status": status, "order": 1, "createdAt": 0,
            "thread": thread.id});
        if matches!(status, "done" | "failed" | "stopped") {
            task["endedAt"] = (crate::store::now_ms() - 1_000).into();
        }
        if let Some(source) = source {
            task["source"] = source;
        }
        hub.store.kv_set(&tasks::key(&bot.id), &json!([task]).to_string()).unwrap();
        thread
    }

    /// Builder's thread `thread-1` that ended `status`, whose thread said something the user hasn't read.
    fn ended(hub: &Hub, status: &str, source: Option<Value>) -> BotConfig {
        let thread = on_thread(hub, &builder(), "thread-1", status, source);
        hub.add_entry(&Lane::main("thread-1"), EntryKind::Agent, 1, &json!({"text": "Done.", "final": true}));
        thread
    }

    fn the_dot(hub: &Hub) -> Option<Dot> {
        let task = tasks::load(&hub.store, "b").remove(0);
        let status = task.status;
        dot(&hub.store, super::since(&hub.store), &task, status)
    }

    fn alerts(rx: &mut tokio::sync::broadcast::Receiver<Value>) -> Vec<Value> {
        std::iter::from_fn(|| rx.try_recv().ok()).filter(|e| e["type"] == "alert").collect()
    }

    #[test]
    fn a_thread_a_bot_started_has_no_dot_and_alerts_no_one() {
        for source in [None, Some(json!({"kind": "routine", "id": "r", "run": "run"}))] {
            let (hub, dir) = hub();
            let thread = ended(&hub, "done", source.clone());
            assert!(!user_started(&hub.store, &thread));
            assert_eq!(the_dot(&hub), None, "{source:?}: a finished, unread thread a bot started stays quiet");
            let wire = tasks::wire(&hub, &hub.store.bot("b").unwrap().unwrap().config);
            assert!(wire[0].get("dot").is_none() && wire[0]["origin"] == "bot", "{wire}");
            let mut rx = hub.events.subscribe();
            push::notify(&hub, &thread, None, "Builder", "Finished.", AlertKind::Done, AlertSource::Reply, None);
            push::notify(&hub, &thread, None, "Builder", "It failed.", AlertKind::Failed, AlertSource::Reply, None);
            assert!(alerts(&mut rx).is_empty(), "{source:?}: no alert");
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn a_thread_the_user_started_is_white_until_seen_and_alerts_as_the_thread() {
        let (hub, dir) = hub();
        let thread = ended(&hub, "done", Some(json!({"kind": "user"})));
        assert_eq!(the_dot(&hub), Some(Dot::Unread));
        let wire = tasks::wire(&hub, &hub.store.bot("b").unwrap().unwrap().config);
        assert_eq!((&wire[0]["dot"], &wire[0]["origin"]), (&json!("unread"), &json!("user")));
        let mut rx = hub.events.subscribe();
        for kind in [AlertKind::Done, AlertKind::Failed, AlertKind::NeedsInput] {
            push::notify(&hub, &thread, None, "Builder", "Finished.", kind, AlertSource::Reply, None);
        }
        let sent = alerts(&mut rx);
        assert_eq!(sent.len(), 3, "{sent:?}");
        for alert in &sent {
            assert_eq!((&alert["alert"]["botId"], &alert["alert"]["threadId"]), (&json!("b"), &json!("thread-1")));
        }
        // A thread's finished reply sounds only at All; what failed or needs the user sounds at every level.
        assert_eq!(sent[0]["alert"]["rings"], json!(["all"]), "{sent:?}");
        assert_eq!(sent[1]["alert"]["rings"], json!(["all", "important", "needed"]), "{sent:?}");
        // The bot's answer in its own chat still sounds at Important.
        let chat = config(&json!({"id": "b-chat-reply", "name": "Builder", "backend": "fixture", "cwd": "/tmp"}));
        push::notify(&hub, &chat, None, "Builder", "Done.", AlertKind::Done, AlertSource::Reply, None);
        assert_eq!(alerts(&mut rx)[0]["alert"]["rings"], json!(["all", "important"]));
        // Seen on any device: the host clears it for all. Seen again changes nothing.
        let mut rx = hub.events.subscribe();
        mark_seen(&hub, "thread-1").unwrap();
        assert_eq!(the_dot(&hub), None);
        assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(|e| e["type"] == "bot"), "every client hears it");
        mark_seen(&hub, "thread-1").unwrap();
        assert!(std::iter::from_fn(|| rx.try_recv().ok()).next().is_none(), "nothing new: no event");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_thread_an_outside_app_started_over_mcp_is_the_users() {
        let (hub, dir) = hub();
        ended(&hub, "done", Some(json!({"kind": "user"})));
        tasks::change(&hub, "b", |tasks| {
            tasks[0].started_by = serde_json::from_value(json!({"client": "c", "label": "App", "level": "full"}))?;
            Ok(())
        })
        .unwrap();
        assert!(tasks::load(&hub.store, "b")[0].started_by.is_some());
        assert_eq!(the_dot(&hub), Some(Dot::Unread));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_working_thread_with_an_unread_reply_waits_for_its_end_to_go_white() {
        let (hub, dir) = hub();
        ended(&hub, "working", Some(json!({"kind": "user"})));
        assert_eq!(the_dot(&hub), None, "its row shows the spinner, so nothing counts it yet");
        tasks::change(&hub, "b", |tasks| {
            tasks[0].status = Status::Done;
            tasks[0].ended_at = Some(crate::store::now_ms());
            Ok(())
        })
        .unwrap();
        assert_eq!(the_dot(&hub), Some(Dot::Unread));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_cards_alert_opens_the_thread_the_user_started_and_else_the_chat_it_is_in() {
        // Ids of its own: alerts are throttled per chat and kind across the tests.
        for (source, thread_id) in [(Some(json!({"kind": "user"})), "thread-card-user"), (None, "thread-card-bot")] {
            let (hub, dir) = hub();
            let bot = json!({"id": thread_id.replace("thread", "bot"), "name": "Builder", "backend": "fixture",
                "cwd": "/tmp"});
            let thread = on_thread(&hub, &bot, thread_id, "working", source.clone());
            let chat = config(&bot);
            let target = card_alert_target(&hub.store, &thread, chat.clone());
            let to_thread = source.is_some();
            assert_eq!(target.id, if to_thread { thread_id } else { chat.id.as_str() }, "{source:?}");
            let mut rx = hub.events.subscribe();
            push::notify(&hub, &target, None, "Builder", "Approve?", AlertKind::NeedsInput, AlertSource::Reply, None);
            let sent = alerts(&mut rx);
            assert_eq!(sent.len(), 1, "{source:?}: a card always alerts: {sent:?}");
            let thread_of = if to_thread { json!(thread_id) } else { Value::Null };
            assert_eq!((&sent[0]["alert"]["botId"], &sent[0]["alert"]["threadId"]), (&json!(chat.id), &thread_of));
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn a_failed_or_stopped_thread_is_red_until_seen_and_amber_wins_while_it_needs_you() {
        for status in ["failed", "stopped"] {
            let (hub, dir) = hub();
            ended(&hub, status, Some(json!({"kind": "user"})));
            assert_eq!(the_dot(&hub), Some(Dot::Failed), "{status}");
            let task = tasks::load(&hub.store, "b").remove(0);
            assert_eq!(dot(&hub.store, super::since(&hub.store), &task, Status::NeedsYou), Some(Dot::NeedsYou));
            mark_seen(&hub, "thread-1").unwrap();
            assert_eq!(the_dot(&hub), None, "{status}: seen");
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn what_a_thread_said_or_how_it_ended_before_dots_began_is_seen() {
        let (hub, dir) = hub();
        ended(&hub, "failed", Some(json!({"kind": "user"})));
        tasks::change(&hub, "b", |tasks| {
            tasks[0].ended_at = Some(1);
            Ok(())
        })
        .unwrap();
        hub.store.kv_set(super::SINCE, &json!({"rev": hub.store.current_rev(), "at": 2}).to_string()).unwrap();
        assert_eq!(the_dot(&hub), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_thread_the_user_stops_is_no_news() {
        for source in [Some(json!({"kind": "user"})), None] {
            let (hub, dir) = hub();
            on_thread(&hub, &builder(), "thread-1", "working", source.clone());
            super::super::stop(&hub, "b", Some("t1")).unwrap();
            assert_eq!(tasks::load(&hub.store, "b")[0].status, Status::Stopped);
            assert_eq!(the_dot(&hub), None, "{source:?}: no red dot");
            let wire = tasks::wire(&hub, &hub.store.bot("b").unwrap().unwrap().config);
            assert!(wire[0].get("dot").is_none(), "{wire}");
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn a_thread_alerts_as_its_bot_does_and_one_without_a_bot_alerts_though_its_box_is_hidden() {
        let user = Some(json!({"kind": "user"}));
        let cases = [
            (
                json!({"id": "b", "name": "No bot", "backend": "fixture", "cwd": "/tmp", "plain": true, "hidden": true,
                "notify": false}),
                "thread-plain",
                1,
            ),
            (
                json!({"id": "b", "name": "Builder", "backend": "fixture", "cwd": "/tmp", "notify": false}),
                "thread-muted",
                0,
            ),
            (
                json!({"id": "b", "name": "Builder", "backend": "fixture", "cwd": "/tmp", "hidden": true}),
                "thread-hidden",
                0,
            ),
        ];
        for (bot, id, expected) in cases {
            let (hub, dir) = hub();
            let thread = on_thread(&hub, &bot, id, "failed", user.clone());
            let mut rx = hub.events.subscribe();
            push::notify(&hub, &thread, None, "No bot", "It failed.", AlertKind::Failed, AlertSource::Reply, None);
            let sent = alerts(&mut rx);
            assert_eq!(sent.len(), expected, "{id}: {sent:?}");
            if let Some(alert) = sent.first() {
                assert_eq!((&alert["alert"]["botId"], &alert["alert"]["threadId"]), (&json!("b"), &json!(id)));
            }
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn an_unseen_thread_of_the_users_stays_listed_past_the_recent_window_and_a_bots_does_not() {
        for (source, listed) in [(Some(json!({"kind": "user"})), true), (None, false)] {
            let (hub, dir) = hub();
            ended(&hub, "done", source.clone());
            // Two days ago: past the day the wire lists ended work for.
            tasks::change(&hub, "b", |tasks| {
                tasks[0].ended_at = Some(crate::store::now_ms() - 2 * 24 * 60 * 60 * 1000);
                Ok(())
            })
            .unwrap();
            let wire = || tasks::wire(&hub, &hub.store.bot("b").unwrap().unwrap().config);
            assert_eq!(wire().as_array().unwrap().len(), usize::from(listed), "{source:?}");
            if listed {
                mark_seen(&hub, "thread-1").unwrap();
                // Seen on one device: every other one gets the row without its dot before it moves to older threads.
                assert!(wire()[0].get("dot").is_none(), "{}", wire());
                tasks::change(&hub, "b", |tasks| {
                    tasks[0].read_at = Some(crate::store::now_ms() - 2 * 24 * 60 * 60 * 1000);
                    Ok(())
                })
                .unwrap();
                assert!(
                    wire().as_array().unwrap().is_empty(),
                    "seen a while ago, it leaves with the rest of the old work"
                );
            }
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}
