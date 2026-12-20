//! Older threads ([older threads](../../../../docs/features/work.md#older-threads)): a box is read whole on every
//! change, so a task leaves it a week after it ended ([`super::KEEP_MS`]) for the archive, and its thread bot, once no
//! task in the box names it, is parked out of `bots`: the transcript, session and folder stay, so the thread still
//! opens, and a message reopens it as before. `threadKeepDays` (kv, the user's choice; none: [`DEFAULT_DAYS`]) deletes a
//! thread that many days after it last ended, with its transcript and own folder; a stored 0 keeps threads for good.

use super::tasks::{self, Task};
use crate::analytics::errors::host_error;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{Archived, BotConfig, Store, UnparkError, now_ms};
use anyhow::{Result, ensure};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

/// The kv key of how many days after it last ended a thread is deleted, 0 never; none: the user never chose.
const KEEP_DAYS: &str = "threadKeepDays";
/// How many days a computer whose user never chose keeps a thread after it last ended.
const DEFAULT_DAYS: u32 = 30;
/// The most days the user may pick: about ten years.
const MOST_DAYS: u32 = 3650;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How often the archive is looked over while the host runs, besides at its start and when the choice changes.
const EVERY: Duration = Duration::from_hours(24);
/// Older threads one page holds at most.
const PAGE: usize = 30;
/// Where tasks went before the archive (`recall_task`'s past): moved in once.
const OLD_PAST: &str = "work-past.";

/// How many days after it last ended a thread is deleted; 0: never.
pub fn keep_days(store: &Store) -> u32 {
    chosen_days(store).unwrap_or(DEFAULT_DAYS)
}

/// The days the user chose, 0 included; none while they never chose ([`DEFAULT_DAYS`] applies).
fn chosen_days(store: &Store) -> Option<u32> {
    store.kv_get(KEEP_DAYS).and_then(|days| days.parse().ok())
}

/// The user's choice: 0 keeps threads for good, else a week to [`MOST_DAYS`] (a thread is in its box its first week).
/// What is older goes now; then apps connected hear a `threadKeepDays` event, the others in their next `hello`.
pub fn set_keep_days(hub: &Arc<Hub>, days: u32) -> Result<()> {
    ensure!(days == 0 || (7..=MOST_DAYS).contains(&days), "keep threads for good (0) or 7 to {MOST_DAYS} days");
    // Kept even when 0 or the default: a choice stays the user's, whatever the default becomes.
    hub.store.kv_set(KEEP_DAYS, &days.to_string())?;
    delete_old(hub);
    announce(hub);
    Ok(())
}

/// The `threadKeepDays` event: apps list their older threads again, without the ones just deleted.
fn announce(hub: &Hub) {
    let _ = hub.events.send(json!({"type": "threadKeepDays", "days": keep_days(&hub.store)}));
}

/// `old`, tasks leaving `bot`'s box (`left`: what stays in it), go to the archive, and the thread bots no task in the
/// box names any more are parked. Refused when the archive can't keep them: they stay in the box.
pub(super) fn put(hub: &Hub, bot: &str, old: &[Task], left: &[Task]) -> Result<()> {
    if old.is_empty() {
        return Ok(());
    }
    let rows: Vec<_> = old
        .iter()
        .filter_map(|task| {
            let data = serde_json::to_string(&Task { report: None, ..task.clone() }).ok()?;
            Some((task.id.clone(), task.thread.clone(), task.ended_at.unwrap_or_else(now_ms), data))
        })
        .collect();
    hub.store.archive_tasks(bot, &rows)?;
    let named: BTreeSet<&str> = left.iter().filter_map(|i| i.thread.as_deref()).collect();
    let threads: BTreeSet<&str> =
        old.iter().filter_map(|i| i.thread.as_deref()).filter(|t| !named.contains(t)).collect();
    for thread in threads {
        let Ok(Some(row)) = hub.store.bot(thread) else { continue };
        if row.deleted {
            continue;
        }
        hub.stop_actor(thread);
        if let Err(error) = hub.store.park_thread(&row.config) {
            tracing::warn!(thread, error = format!("{error:#}"), "couldn't park a thread");
        }
    }
    Ok(())
}

/// `bot`'s task `id` back in its box from the archive, with its thread, for the user to write to it, try it again or
/// remove it. Nothing when it is in the box.
pub fn bring_back(hub: &Hub, bot: &str, id: &str) -> Result<()> {
    let _g = tasks::lock(hub);
    let mut tasks = tasks::load(&hub.store, bot);
    if tasks.iter().any(|i| i.id == id) {
        return Ok(());
    }
    let mut unreadable_settings = false;
    let thread = hub.store.restore_archived_task(bot, id, &tasks::key(bot), |tx, data| {
        let mut task: Task = serde_json::from_str(data)?;
        let thread = task.thread.clone();
        if let Some(thread) = &thread {
            let own = if tasks.iter().any(|t| t.thread.as_deref() == Some(thread)) {
                Some(tasks::own_of(&tasks, thread))
            } else {
                let (archived, skipped) = Store::archived_by_thread_in(tx, bot, thread)?;
                unreadable_settings = skipped;
                archived
                    .iter()
                    .find_map(|data| {
                        let task = read(data);
                        unreadable_settings |= task.is_none();
                        task
                    })
                    .map(|last| tasks::own_of(std::slice::from_ref(&last), thread))
            };
            if let Some(own) = own {
                task.setup.keep_own(own);
            }
        }
        tasks.push(task);
        Ok((thread, serde_json::to_string(&tasks)?))
    })?;
    if unreadable_settings {
        analytics::capture(
            hub,
            Event::ThreadArchiveReadFailed,
            Map::from_iter([("stage".into(), "restore_settings".into())]),
        );
    }
    if let Some(thread) = thread {
        super::follow_now(hub, bot, &tasks, &thread);
    }
    Ok(())
}

/// [`bring_back`], once `check` lets an archived task `id` out: a refused one stays in the archive, its thread parked.
pub(super) fn bring_back_if(hub: &Hub, bot: &str, id: &str, check: impl FnOnce(&Task) -> Result<()>) -> Result<()> {
    if let Some(archived) = task(&hub.store, bot, id) {
        check(&archived)?;
    }
    bring_back(hub, bot, id)
}

/// An archived task as kept; one that can't be read is left out, and said.
fn read(data: &str) -> Option<Task> {
    serde_json::from_str(data)
        .inspect_err(|error| tracing::warn!(error = format!("{error:#}"), "couldn't read an archived task"))
        .ok()
}

/// Thread bot `id` of `bot`'s, parked or not.
pub(crate) fn thread(store: &Store, bot: &str, id: &str) -> Option<BotConfig> {
    let row = store.bot(id).ok().flatten().filter(|r| !r.deleted).map(|r| r.config);
    row.or_else(|| store.parked_thread(id).ok().flatten()).filter(|c| c.thread_of.as_deref() == Some(bot))
}

/// `bot`'s archived task `id`.
pub(super) fn task(store: &Store, bot: &str, id: &str) -> Option<Task> {
    read(&store.archived_task(bot, id).ok().flatten()?)
}

/// The archived task `thread` worked last, of `bot`'s.
pub(super) fn last_of(store: &Store, bot: &str, thread: &str) -> Option<Task> {
    let all = store.archived_by_thread(bot, thread).ok()?;
    all.iter().find_map(|data| read(data))
}

/// `bot`'s archived tasks that ended at `since` or later, newest first, `most` at most (`recall_task`).
pub(super) fn recent(store: &Store, bot: &str, since: i64, most: usize) -> Vec<Task> {
    let all = store.archived_of(bot, since, i64::try_from(most).unwrap_or(i64::MAX)).unwrap_or_default();
    all.iter().filter_map(|data| read(data)).collect()
}

/// A deleted bot's archive goes with it, and its parked threads with their transcripts.
pub(super) fn forget(hub: &Hub, bot: &str) {
    let old: Vec<Task> = match hub.store.drop_archived_of(bot) {
        Ok(all) => all.iter().filter_map(|data| read(data)).collect(),
        Err(error) => {
            tracing::warn!(bot, error = format!("{error:#}"), "couldn't drop a bot's archive");
            Vec::new()
        }
    };
    super::plain::forget_folders(&old);
    super::plan::forget(&old);
    for thread in hub.store.parked_of(bot).unwrap_or_default() {
        delete_parked(hub, &thread);
    }
}

/// Parked thread `id` goes for good, as a thread bot does (`Hub::delete_bot`).
fn delete_parked(hub: &Hub, id: &str) {
    // The shared helper logs failures; explicit bot deletion is not expiry.
    let _ = finish_parked_deletion(hub, id, hub.store.unpark_thread(id).map(|_| ()));
}

fn finish_parked_deletion(hub: &Hub, id: &str, unparked: Result<(), UnparkError>) -> Result<(), &'static str> {
    unparked
        .map_err(UnparkError::category)
        .and_then(|()| hub.delete_bot(id).map_err(|_| "delete"))
        .and_then(|()| hub.store.finish_expired_thread(id).map_err(|_| "storage"))
        .inspect_err(|&category| tracing::warn!(thread = id, category, "couldn't remove an old thread"))
}

/// The threads that last ended longer ago than the user keeps them go, and apps connected list theirs again.
pub fn prune(hub: &Arc<Hub>) {
    if delete_old(hub) {
        announce(hub);
    }
}

/// The threads that last ended longer ago than the user keeps them go, with their transcripts and own folders;
/// whether any went.
fn delete_old(hub: &Arc<Hub>) -> bool {
    delete_old_with(hub, |data| serde_json::from_str(data))
}

fn delete_old_with(hub: &Arc<Hub>, decode: impl Fn(&str) -> serde_json::Result<Task>) -> bool {
    let chosen = chosen_days(&hub.store);
    let days = chosen.unwrap_or(DEFAULT_DAYS);
    // Keeping forever starts no new deletions, but an already expired transcript may still need removing.
    let before = if days == 0 { i64::MIN } else { now_ms() - i64::from(days) * DAY_MS };
    let expired = {
        let _g = tasks::lock(hub);
        let active: BTreeMap<_, BTreeSet<_>> = tasks::bots(&hub.store)
            .into_iter()
            .map(|bot| {
                let ids = tasks::load(&hub.store, &bot).into_iter().map(|task| task.id).collect();
                (bot, ids)
            })
            .collect();
        hub.store.drop_archived_before(before, decode, |bot, task, archived| {
            super::plan::kept_for_work(task, |id| active.get(bot).is_some_and(|ids| ids.contains(id)) || archived(id))
        })
    };
    let expired = match expired {
        Ok(expired) => expired,
        Err(error) => {
            host_error!(hub, "couldn't delete old threads", error: &error, category = "storage");
            return false;
        }
    };
    if expired.unreadable_owner {
        analytics::capture(
            hub,
            Event::ThreadArchiveReadFailed,
            Map::from_iter([("stage".into(), "expiry_owner".into())]),
        );
    }
    super::plain::forget_folders(&expired.tasks);
    super::plan::forget(&expired.tasks);
    super::worktree::leave(Some(hub), &expired.tasks);
    for (id, unparked) in expired.threads {
        if let Err(category) = finish_parked_deletion(hub, &id, unparked) {
            analytics::capture(hub, Event::ThreadExpiryFailed, Map::from_iter([("error".into(), category.into())]));
        }
    }
    if expired.tasks.is_empty() {
        return false;
    }
    let count = expired.tasks.len();
    tracing::info!(count, days, "deleted old threads");
    let properties = json!({"count": count, "days": days, "default": chosen.is_none()});
    analytics::capture(hub, Event::ThreadsDeleted, properties.as_object().cloned().unwrap_or_default());
    true
}

/// `olderThreads`: the ended threads of `only` bot, or of every bot on the computer, that ended before `before` (none:
/// the first page), newest first, [`PAGE`] at a time but never splitting the ones that ended at once; the wire carries
/// only the last day's. Each is its bot's `work` row with `botId`.
pub fn older(hub: &Hub, only: Option<&str>, before: Option<i64>) -> Result<Value> {
    let (threads, more) = older_page(hub, only, before.unwrap_or(i64::MAX))?;
    let properties = json!({"count": threads.len(), "more": more, "first": before.is_none()});
    analytics::capture(hub, Event::OlderThreadsListed, properties.as_object().cloned().unwrap_or_default());
    Ok(json!({"threads": threads, "more": more}))
}

/// [`older`]'s page, newest first, and whether more come after it.
pub fn older_page(hub: &Hub, only: Option<&str>, before: i64) -> Result<(Vec<Value>, bool)> {
    let lives = |bot: &str| hub.store.bot(bot).ok().flatten().is_some_and(|r| !r.deleted);
    let mut found: Vec<(String, Task)> = tasks::bots(&hub.store)
        .into_iter()
        .filter(|bot| only.is_none_or(|only| only == bot) && lives(bot))
        .flat_map(|bot| {
            let ended = tasks::load(&hub.store, &bot).into_iter().filter(|t| t.status.ended());
            ended.map(move |task| (bot.clone(), task)).collect::<Vec<_>>()
        })
        .filter(|(_, task)| task.ended_at.is_some_and(|at| at < before))
        .collect();
    let page = i64::try_from(PAGE + 1).unwrap_or(i64::MAX);
    let add = |archived: Vec<Archived>, found: &mut Vec<(String, Task)>| {
        for a in archived {
            if let Some(task) = read(&a.data)
                && lives(&a.bot)
                && !found.iter().any(|(bot, t)| *bot == a.bot && t.id == task.id)
            {
                found.push((a.bot, task));
            }
        }
    };
    add(hub.store.archived_before(only, before, page)?, &mut found);
    found.sort_by_key(|(_, task)| std::cmp::Reverse(task.ended_at));
    let more = found.len() > PAGE;
    // The next page asks before the last row's end: every other that ended then comes on this one.
    if let Some(edge) = found.get(PAGE.saturating_sub(1)).and_then(|(_, t)| t.ended_at)
        && more
    {
        found.retain(|(_, t)| t.ended_at >= Some(edge));
        add(hub.store.archived_at(only, edge)?, &mut found);
    } else {
        found.truncate(PAGE);
    }
    let own = tasks::own_approvals(found.iter().map(|(_, task)| task));
    let threads: Vec<Value> = found
        .into_iter()
        .map(|(bot, task)| {
            let thread = task.thread.as_deref().and_then(|id| thread(&hub.store, &bot, id));
            let on = thread.as_ref().map(|c| tasks::runs(&hub.store, c));
            let context = task.thread.as_deref().and_then(|id| super::context_use::wire(&hub.store, id));
            let status = task.status;
            let own_approval = tasks::keeps_own(&task, &own);
            let runs_on = on.as_ref().map(|on| on.agent.clone());
            let plan = super::plan::row_fields(&hub.store, &task, status);
            let mut row = tasks::row(task, status, "", None, false, thread.as_ref().map(|c| &c.cwd), runs_on);
            if let Some(fields) = row.as_object_mut() {
                fields.extend(plan);
            }
            // No plan ring: an older thread's row is paged once and kept, so a reading couldn't move it; it shows one again
            // once it works again, back in its bot's `work`.
            if let Some(on) = on {
                on.put(&mut row, own_approval);
            }
            if let Some(context) = context {
                row["context"] = context;
            }
            row["botId"] = bot.into();
            row
        })
        .collect();
    Ok((threads, more))
}

/// Every box's tasks that ended over a week ago go to the archive, then what the user keeps no longer goes; once a
/// day for as long as the host runs (host start does both itself).
pub fn look_daily(hub: &Arc<Hub>) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let hub = Arc::downgrade(hub);
    runtime.spawn(async move {
        loop {
            tokio::time::sleep(EVERY).await;
            let Some(hub) = hub.upgrade() else { return };
            let looked = tokio::task::spawn_blocking(move || {
                for bot in tasks::bots(&hub.store) {
                    super::age(&hub, &bot);
                }
                prune(&hub);
            });
            if let Err(error) = looked.await {
                tracing::warn!(error = format!("{error:#}"), "the daily look at old threads failed");
            }
        }
    });
}

/// The tasks a host from before the archive kept for `recall_task` (`work-past.<bot>`) move into it, once.
pub(super) fn move_old_past(hub: &Hub) {
    for key in hub.store.kv_prefix(OLD_PAST) {
        let Some(bot) = key.strip_prefix(OLD_PAST) else { continue };
        let old: Vec<Task> =
            hub.store.kv_get(&key).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
        // The box keeps a thread a task in it still names.
        let left = tasks::load(&hub.store, bot);
        if let Err(error) = put(hub, bot, &old, &left).and_then(|()| hub.store.kv_delete(&key)) {
            tracing::warn!(bot, error = format!("{error:#}"), "couldn't move a bot's past tasks");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::{EntryKind, Lane};

    const THREAD: &str = "thread-old";

    /// Bot `b1` with one thread the user started, ended `days` ago, whose transcript holds one step.
    fn ended_thread(days: i64) -> Arc<Hub> {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot(THREAD, "Mika", "/tmp/work") };
        hub.store.save_bot(&thread).expect("saved");
        let step = json!({"text": "all done"});
        hub.store.insert_entry(&Lane::main(THREAD), EntryKind::Agent, 1, &step).expect("a step");
        let task = json!([{"id": "t1", "title": "Fix login", "brief": "x", "status": "done", "order": 0,
            "createdAt": 0, "endedAt": now_ms() - days * DAY_MS, "thread": THREAD, "source": {"kind": "user"}}]);
        hub.store.kv_set("work.b1", &task.to_string()).expect("a box");
        hub
    }

    /// A plan whose turn ended long ago with no work started from it: `started` names the work, if any.
    fn ended_plan(started: &[&str]) -> Arc<Hub> {
        let hub = ended_thread(10);
        let mut box_: Value = serde_json::from_str(&hub.store.kv_get("work.b1").expect("a box")).expect("json");
        box_[0]["kind"] = "plan".into();
        box_[0]["started"] = json!(started);
        hub.store.kv_set("work.b1", &box_.to_string()).expect("a box");
        hub
    }

    #[test]
    fn a_plan_not_started_yet_stays_open_in_the_box_not_done() {
        let hub = ended_plan(&[]);
        super::super::age(&hub, "b1");
        assert_eq!(tasks::load(&hub.store, "b1").len(), 1, "an open plan stays in the box");
        let cfg = hub.store.bot("b1").expect("read").expect("a bot").config;
        let row = &tasks::wire(&hub, &cfg)[0];
        assert_eq!((row["kind"].as_str(), row["planOpen"].as_bool()), (Some("plan"), Some(true)), "listed as open");
    }

    #[test]
    fn a_plan_whose_start_card_waits_needs_you_and_is_not_marked_open() {
        let hub = ended_plan(&[]);
        let data = crate::chat::decision::card(
            "Start working on this plan?",
            &["Start working".into(), "Not yet".into()],
            Some(0),
            crate::chat::decision::Answers::OptionsOnly,
        );
        let card = hub.add_entry(&Lane::main(THREAD), EntryKind::Notice, 1, &data).expect("a card");
        let mut box_: Value = serde_json::from_str(&hub.store.kv_get("work.b1").expect("a box")).expect("json");
        box_[0]["startCard"] = card.id.into();
        hub.store.kv_set("work.b1", &box_.to_string()).expect("a box");
        let cfg = hub.store.bot("b1").expect("read").expect("a bot").config;
        let row = &tasks::wire(&hub, &cfg)[0];
        assert_eq!(
            (row["status"].as_str(), row.get("planOpen")),
            (Some("needsYou"), None),
            "listed once, as needing you"
        );
        assert_eq!(tasks::outside(&hub, &cfg, &hub.runtime("b1")).0, crate::hub::BotStatus::NeedsYou);

        // The host restarts before the user answers: the card expires and the plan stops asking for them.
        hub.store.expire_pending().expect("expired");
        let row = &tasks::wire(&hub, &cfg)[0];
        assert_eq!(
            (row["status"].as_str(), row.get("startCard"), row["planOpen"].as_bool()),
            (Some("done"), None, Some(true)),
            "open again, so the agent can ask once more"
        );
    }

    #[test]
    fn a_plan_whose_question_card_waits_needs_you_and_is_not_marked_open() {
        let hub = ended_plan(&[]);
        hub.set_runtime(THREAD, |rt| rt.status = crate::hub::BotStatus::NeedsYou);
        let cfg = hub.store.bot("b1").expect("read").expect("a bot").config;
        let row = &tasks::wire(&hub, &cfg)[0];
        assert_eq!(
            (row["status"].as_str(), row.get("planOpen")),
            (Some("needsYou"), None),
            "an open request_decision card reads like an open start card"
        );
    }

    #[test]
    fn a_plan_work_started_from_ends_like_a_thread() {
        let hub = ended_plan(&["w1"]);
        super::super::age(&hub, "b1");
        assert_eq!(tasks::load(&hub.store, "b1").len(), 0, "a plan that became work is a record, archived as usual");
    }

    #[tokio::test]
    async fn a_plan_stays_readable_while_its_work_is_live_archived_or_cannot_be_pruned() {
        const CHILD: &str = "thread-from-plan";
        let hub = ended_plan(&["work"]);
        let parent = tasks::load(&hub.store, "b1").remove(0);
        hub.store.save_plan(THREAD, "Login", "Review the login form", 1).unwrap();
        super::super::age(&hub, "b1");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot(CHILD, "Mika", "/tmp/work") };
        hub.store.save_bot(&thread).unwrap();
        let mut work = Task {
            id: "work".into(),
            kind: tasks::Kind::Work,
            thread: Some(CHILD.into()),
            started: Vec::new(),
            from_plan: Some(tasks::FromPlan { task: parent.id.clone(), version: 1 }),
            ended_at: Some(now_ms()),
            ..parent
        };
        hub.store.kv_set("work.b1", &json!([work]).to_string()).unwrap();
        let read = || super::super::plan::read(&hub.store, "b1", "t1", Some(1));
        set_keep_days(&hub, 7).unwrap();
        assert_eq!(read().unwrap()["text"], "Review the login form");
        put(&hub, "b1", std::slice::from_ref(&work), &[]).unwrap();
        hub.store.kv_set("work.b1", "[]").unwrap();
        prune(&hub);
        assert_eq!(read().unwrap()["text"], "Review the login form");
        work.ended_at = Some(now_ms() - 10 * DAY_MS);
        put(&hub, "b1", std::slice::from_ref(&work), &[]).unwrap();
        Store::with_unpark_failures(CHILD, "unused", "test error", || prune(&hub));
        assert!(hub.store.archived_task("b1", "work").unwrap().is_some());
        assert!(hub.store.parked_thread(THREAD).unwrap().is_some());
        assert_eq!(read().unwrap()["text"], "Review the login form");
        prune(&hub);
        assert!(hub.store.archived_task("b1", "work").unwrap().is_none());
        assert!(read().is_err());
        assert!(hub.store.plan(THREAD, Some(1)).unwrap().is_none());
    }

    #[test]
    fn a_thread_ended_weeks_ago_leaves_the_box_and_still_opens_and_lists() {
        let hub = ended_thread(10);
        super::super::age(&hub, "b1");
        assert_eq!(tasks::load(&hub.store, "b1").len(), 0, "out of the box");
        assert!(hub.store.bot(THREAD).expect("read").is_none(), "parked out of the bots");
        let opened = super::super::entries(&hub, "b1", THREAD, 500).expect("it opens");
        assert_eq!(
            (opened["thread"]["title"].as_str(), opened["entries"].as_array().map(Vec::len)),
            (Some("Fix login"), Some(1))
        );
        super::super::context_use::record(&hub, THREAD, 176_000, 200_000);
        let weekly = crate::usage::Window::new("seven_day", "Weekly", 42.0, None);
        hub.update_usage(|u| u.land_for_test("claude", vec![weekly]));
        let page = older(&hub, None, None).expect("a page");
        let row = &page["threads"][0];
        assert_eq!(row["context"], json!({"used": 176_000, "size": 200_000}), "its context, as when it ended");
        assert!(row.get("plan").is_none(), "no ring: a paged row would keep a reading that moves on");
        assert_eq!(
            (
                row["botId"].as_str(),
                row["id"].as_str(),
                row["talk"].as_bool(),
                row["folder"].as_str(),
                row["runsOn"].is_string()
            ),
            (Some("b1"), Some("t1"), Some(true), Some("/tmp/work"), true)
        );
        assert_eq!(page["more"], false);
        let earlier = older(&hub, Some("b1"), row["endedAt"].as_i64()).expect("the next page");
        assert_eq!(earlier["threads"], json!([]));
    }

    #[test]
    fn an_archived_thread_comes_back_whole_to_be_written_to() {
        let hub = ended_thread(10);
        super::super::age(&hub, "b1");
        bring_back(&hub, "b1", "t1").expect("back");
        assert_eq!(tasks::load(&hub.store, "b1").iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t1"]);
        assert!(hub.store.bot(THREAD).expect("read").is_some_and(|r| !r.deleted), "its thread bot is back");
        assert!(
            older(&hub, None, None).expect("a page")["threads"].as_array().is_some_and(|t| t.len() == 1),
            "listed once"
        );
    }

    #[test]
    fn a_thread_back_from_the_archive_is_approved_as_its_bot_is_now() {
        let approvals = |setup: Value| {
            let hub = ended_thread(10);
            let mut box_: Value = serde_json::from_str(&hub.store.kv_get("work.b1").expect("a box")).expect("json");
            box_[0]["setup"] = setup;
            hub.store.kv_set("work.b1", &box_.to_string()).expect("a box");
            super::super::age(&hub, "b1");
            let bypass = BotConfig { mode: Some("bypassPermissions".into()), ..bot("b1", "Mika", "/tmp") };
            hub.store.save_bot(&bypass).expect("saved");
            super::super::bot_changed(&hub, &bypass);
            bring_back(&hub, "b1", "t1").expect("back");
            let row = hub.store.bot(THREAD).expect("read").expect("its thread bot").config;
            row.mode
        };
        assert_eq!(approvals(json!({})).as_deref(), Some("bypassPermissions"), "a change while parked");
        let own = json!({"approval": {"mode": "plan"}});
        assert_eq!(approvals(own).as_deref(), Some("plan"), "the user's own approvals stay");
    }

    #[test]
    fn a_thread_back_from_the_archive_falls_back_as_its_bot_does_now() {
        let hub = ended_thread(10);
        super::super::age(&hub, "b1");
        let codex = crate::store::Fallback { backend: "codex".into(), ..Default::default() };
        let moved = BotConfig { login_profile: Some("p1".into()), fallbacks: vec![codex], ..bot("b1", "Mika", "/tmp") };
        hub.store.save_bot(&moved).expect("saved");
        super::super::bot_changed(&hub, &moved);
        bring_back(&hub, "b1", "t1").expect("back");
        let row = hub.store.bot(THREAD).expect("read").expect("its thread bot").config;
        assert_eq!(row.login_profile, None, "its own login stays");
        let behind: Vec<_> = row.fallbacks.iter().map(|f| (f.backend.as_str(), f.login_profile.as_deref())).collect();
        assert_eq!(behind, [("claude", Some("p1")), ("codex", None)], "a change while parked");
    }

    #[tokio::test]
    async fn old_threads_go_after_thirty_days_unless_the_user_picks_otherwise() {
        let hub = ended_thread(20);
        super::super::age(&hub, "b1");
        prune(&hub);
        assert_eq!(keep_days(&hub.store), 30, "30 days when the user never chose");
        assert!(super::super::entries(&hub, "b1", THREAD, 500).is_ok(), "20 days is within the default");
        assert!(set_keep_days(&hub, 3).is_err() && set_keep_days(&hub, 4000).is_err(), "a week to ten years");
        set_keep_days(&hub, 7).expect("set");
        assert!(super::super::entries(&hub, "b1", THREAD, 500).is_err(), "gone");
        assert_eq!(hub.store.history(THREAD, i64::MAX, 10).expect("read").len(), 0, "with its transcript");
        assert!(hub.store.parked_thread(THREAD).expect("read").is_none());
    }

    /// Whether each `threads_deleted` event `hub` queued so far came from the default.
    fn deleted_by_default(hub: &Hub) -> Vec<Value> {
        let sent = analytics::tests::drained(hub);
        sent.into_iter()
            .filter(|e| e["event"] == "threads_deleted")
            .map(|e| e["properties"]["default"].clone())
            .collect()
    }

    #[tokio::test]
    async fn a_computer_that_never_chose_deletes_threads_past_thirty_days() {
        let hub = ended_thread(40);
        super::super::age(&hub, "b1");
        prune(&hub);
        assert!(super::super::entries(&hub, "b1", THREAD, 500).is_err(), "40 days is past the default");
        assert_eq!(deleted_by_default(&hub), [json!(true)]);
    }

    #[tokio::test]
    async fn a_chosen_thirty_days_deletes_at_once_and_says_it_was_chosen() {
        let hub = ended_thread(40);
        super::super::age(&hub, "b1");
        set_keep_days(&hub, 30).expect("set");
        assert!(super::super::entries(&hub, "b1", THREAD, 500).is_err(), "no wait for a choice");
        assert_eq!(deleted_by_default(&hub), [json!(false)]);
    }

    #[tokio::test]
    async fn keep_forever_is_a_choice_the_default_never_overrides() {
        let hub = ended_thread(40);
        super::super::age(&hub, "b1");
        set_keep_days(&hub, 0).expect("forever");
        assert_eq!((keep_days(&hub.store), chosen_days(&hub.store)), (0, Some(0)), "stored, not the default");
        prune(&hub);
        assert!(super::super::entries(&hub, "b1", THREAD, 500).is_ok(), "kept for good");
        set_keep_days(&hub, 30).expect("set");
        assert_eq!(chosen_days(&hub.store), Some(30), "picking the default is a choice too");
    }

    #[tokio::test]
    async fn the_daily_look_tells_apps_when_it_deleted_threads() {
        let hub = ended_thread(40);
        super::super::age(&hub, "b1");
        hub.store.kv_set(KEEP_DAYS, "30").expect("kept 30 days");
        let mut events = hub.events.subscribe();
        let mut told = || {
            std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e["type"] == "threadKeepDays").collect::<Vec<_>>()
        };
        prune(&hub);
        assert_eq!(told(), [json!({"type": "threadKeepDays", "days": 30})]);
        prune(&hub);
        assert!(told().is_empty(), "nothing deleted, nothing said");
    }

    fn reject_transcript_delete(hub: &Hub) {
        hub.store
            .with_immediate(|tx| {
                tx.execute_batch(
                    "CREATE TEMP TRIGGER reject_transcript_delete BEFORE DELETE ON entries
                     WHEN OLD.bot_id = 'thread-old' BEGIN SELECT RAISE(ABORT, 'transient failure'); END;",
                )?;
                Ok(())
            })
            .expect("inject a transcript deletion failure");
    }

    #[tokio::test]
    async fn prune_retries_an_expired_transcript_after_its_deletion_fails() {
        let hub = ended_thread(40);
        super::super::age(&hub, "b1");
        hub.store.kv_set(KEEP_DAYS, "30").expect("expire old threads");
        reject_transcript_delete(&hub);
        prune(&hub);
        assert_eq!(hub.store.history(THREAD, i64::MAX, 10).expect("read").len(), 1);
        assert!(hub.store.archived_task("b1", "t1").expect("read").is_none());
        prune(&hub);

        hub.store
            .with_immediate(|tx| {
                tx.execute_batch("DROP TRIGGER reject_transcript_delete")?;
                Ok(())
            })
            .expect("allow deletion");
        hub.store.kv_set(KEEP_DAYS, "0").expect("keep future threads forever");
        prune(&hub);
        assert!(hub.store.history(THREAD, i64::MAX, 10).expect("read").is_empty(), "the next prune retries deletion");
        assert!(hub.store.archived_task("b1", "t1").expect("read").is_none());
        let rev = hub.store.current_rev();
        prune(&hub);
        assert_eq!(hub.store.current_rev(), rev, "the completed deletion is not repeated");

        let sent = analytics::tests::drained(&hub);
        let failures = sent.iter().filter(|event| event["event"] == "thread_expiry_failed").collect::<Vec<_>>();
        assert_eq!(failures.len(), 2, "each failure counts, even when only a pending deletion was retried");
        for failure in failures {
            assert_eq!(failure["properties"]["error"], "delete");
            let payload = failure.to_string();
            assert!([THREAD, "transient failure", "all done"].iter().all(|marker| !payload.contains(marker)));
        }
        assert_eq!(sent.iter().filter(|event| event["event"] == "threads_deleted").count(), 1);
    }

    #[tokio::test]
    async fn prune_keeps_failed_threads_retryable_while_removing_the_others() {
        use crate::LockExt;
        use std::sync::Mutex;

        const READ: &str = "thread-a-read";
        const DECODE: &str = "thread-b-decode";
        const CONFIG: &str = "synthetic private archive config";
        const DETAIL: &str = "synthetic private unpark error";
        const SKILL: &str = "synthetic private skill description";

        #[derive(Clone, Default)]
        struct Log(Arc<Mutex<Vec<u8>>>);

        impl std::io::Write for Log {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.locked().extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        // Keep tracing off its single-dispatch fast path: an untraced test can register this warning first.
        let _untraced = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let hub = ended_thread(40);
        let template = tasks::load(&hub.store, "b1").pop().expect("an ended task");
        let cases = [("read-task", READ, "storage"), ("decode-task", DECODE, "decode")];
        let mut skills = Vec::new();
        for (task, thread, _) in cases {
            let cfg = BotConfig { thread_of: Some("b1".into()), ..bot(thread, CONFIG, "/tmp/work") };
            hub.store.save_bot(&cfg).expect("saved");
            hub.store.set_session(thread, Some(task)).expect("a session");
            hub.store.insert_entry(&Lane::main(thread), EntryKind::Agent, 1, &json!({"text": CONFIG})).expect("a step");
            let task = Task { id: task.into(), thread: Some(thread.into()), ..template.clone() };
            put(&hub, "b1", std::slice::from_ref(&task), &[]).expect("archived");
            skills.push(
                json!({"id": task.id, "name": task.id, "description": SKILL, "source": "custom", "writtenBy": thread}),
            );
        }
        hub.store.kv_set("skills", &json!(skills).to_string()).expect("legacy skills");
        let authors = crate::market::skills(&hub.store);
        assert_eq!(
            authors.iter().map(|skill| skill.written_by.as_deref()).collect::<Vec<_>>(),
            [Some(READ), Some(DECODE)]
        );
        super::super::age(&hub, "b1");
        hub.store.kv_set(KEEP_DAYS, "30").expect("expire old threads");
        let archived = |task| hub.store.archived_task("b1", task).expect("archive read");
        let originals = cases.map(|(task, _, _)| archived(task).expect("the archived task"));

        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move || writer.clone()).finish();
        Store::with_unpark_failures(READ, DECODE, DETAIL, || {
            tracing::subscriber::with_default(subscriber, || prune(&hub));
        });

        assert!(archived("t1").is_none());
        assert!(hub.store.parked_thread(THREAD).expect("read").is_none());
        assert!(hub.store.history(THREAD, i64::MAX, 10).expect("read").is_empty());
        assert_eq!(crate::market::skills(&hub.store), authors);
        let sent = analytics::tests::drained(&hub);
        let failures = sent
            .iter()
            .filter(|event| event["event"] == "thread_expiry_failed")
            .map(|event| &event["properties"]["error"])
            .collect::<Vec<_>>();
        assert_eq!(failures, [&json!("storage"), &json!("decode")]);
        let log = String::from_utf8(log.0.locked().clone()).expect("log");
        assert!([CONFIG, DETAIL, SKILL].iter().all(|marker| !log.contains(marker)));
        for ((task, thread, category), original) in cases.into_iter().zip(originals) {
            assert!(log.lines().any(|line| line.contains("couldn't remove an old thread")
                && line.contains(&format!("thread={thread:?}"))
                && line.contains(&format!("category={category:?}"))));
            assert_eq!(archived(task).as_deref(), Some(original.as_str()));
            assert!(hub.store.bot(thread).expect("read").is_none());
            assert!(hub.store.parked_thread(thread).expect("read").is_some());
            assert_eq!(hub.store.history(thread, i64::MAX, 10).expect("read").len(), 1);
            bring_back(&hub, "b1", task).expect("restore the archived thread after a transient failure");
            let restored = hub.store.bot(thread).expect("read").expect("restored thread bot");
            assert_eq!(restored.session_id.as_deref(), Some(task));
        }
        crate::market::adopt_thread_skills(&hub.store).expect("adopt the skills after recovery");
        assert_eq!(
            crate::market::skills(&hub.store).iter().map(|skill| skill.written_by.as_deref()).collect::<Vec<_>>(),
            [Some("b1"), Some("b1")]
        );
    }

    #[test]
    fn a_thread_back_from_the_archive_goes_on_in_its_session() {
        let hub = ended_thread(10);
        hub.store.set_session(THREAD, Some("s1")).expect("a session");
        super::super::age(&hub, "b1");
        bring_back(&hub, "b1", "t1").expect("back");
        let row = hub.store.bot(THREAD).expect("read").expect("its thread bot");
        assert_eq!(row.session_id.as_deref(), Some("s1"));
        assert!(hub.store.archived_task("b1", "t1").expect("read").is_none(), "out of the archive");
    }

    #[test]
    fn a_restored_task_uses_the_threads_latest_settings() {
        for latest_in_box in [false, true] {
            let hub = ended_thread(12);
            hub.store.set_session(THREAD, Some("s1")).expect("a session");
            let mut latest = tasks::load(&hub.store, "b1").remove(0);
            super::super::age(&hub, "b1");
            latest.id = "later".into();
            latest.ended_at = latest.ended_at.map(|at| at + 1);
            latest.setup.approval = Some(tasks::Approval { mode: Some("plan".into()) });
            latest.setup.fast_mode = Some(true);
            if latest_in_box {
                hub.store.kv_set("work.b1", &serde_json::to_string(&[latest]).expect("box")).expect("save");
            } else {
                put(&hub, "b1", &[latest], &[]).expect("archive");
            }

            bring_back(&hub, "b1", "t1").expect("restore the older task");
            let restored = tasks::load(&hub.store, "b1").into_iter().find(|task| task.id == "t1").expect("back");
            assert_eq!(restored.setup.approval.and_then(|approval| approval.mode).as_deref(), Some("plan"));
            assert_eq!(restored.setup.fast_mode, Some(true));
            assert_eq!(
                hub.store.bot(THREAD).expect("read").expect("restored thread").session_id.as_deref(),
                Some("s1")
            );
        }
    }

    #[test]
    fn a_restored_task_uses_readable_settings_after_a_damaged_archive_row() {
        use rusqlite::types::Value;

        for damaged in [Value::Blob(vec![0xff]), Value::Text(r#"{"id":false}"#.into())] {
            let hub = ended_thread(12);
            hub.store.set_session(THREAD, Some("s1")).expect("a session");
            let mut latest = tasks::load(&hub.store, "b1").remove(0);
            super::super::age(&hub, "b1");
            latest.id = "readable-settings".into();
            latest.ended_at = latest.ended_at.map(|at| at + 1);
            latest.setup.fast_mode = Some(true);
            put(&hub, "b1", &[latest], &[]).expect("archive");
            hub.store
                .with_immediate(|tx| {
                    tx.execute(
                        "INSERT INTO thread_archive(bot, task, thread, ended_at, data)
                         SELECT bot, 'damaged', thread, ended_at + 1, ?1
                         FROM thread_archive WHERE task = 'readable-settings'",
                        [damaged],
                    )?;
                    Ok(())
                })
                .expect("unreadable settings row");

            hub.analytics.set_enabled(&hub.store, true).expect("enable test queue");
            bring_back(&hub, "b1", "t1").expect("restore healthy task");
            let events = analytics::tests::drained(&hub);
            let matching: Vec<_> =
                events.iter().filter(|event| event["event"] == "thread_archive_read_failed").collect();
            assert_eq!(matching.len(), 1);
            assert_eq!(matching[0]["properties"]["stage"], "restore_settings");
            let restored = tasks::load(&hub.store, "b1").into_iter().find(|task| task.id == "t1").expect("back");
            assert_eq!(restored.setup.fast_mode, Some(true));
            assert_eq!(hub.store.bot(THREAD).expect("read").expect("thread").session_id.as_deref(), Some("s1"));
            assert!(hub.store.archived_task("b1", "t1").expect("read").is_none());
        }
    }

    #[test]
    fn a_failed_box_write_rolls_back_the_archive_restore() {
        use rusqlite::OptionalExtension;

        let hub = ended_thread(10);
        hub.store.set_session(THREAD, Some("s1")).expect("a session");
        super::super::age(&hub, "b1");
        let state = || {
            let archived = hub.store.archived_task("b1", "t1").expect("archive read");
            let parked = hub
                .store
                .with_immediate(|tx| {
                    Ok(tx
                        .query_row("SELECT session_id FROM parked_threads WHERE id = ?1", [THREAD], |r| {
                            r.get::<_, String>(0)
                        })
                        .optional()?)
                })
                .expect("parked session read");
            let active = hub.store.bot(THREAD).expect("active thread read").map(|row| row.session_id);
            let work = hub.store.kv_read("work.b1").expect("box read");
            (archived, parked, active, work, hub.store.current_rev())
        };
        let before = state();
        assert!(before.0.is_some() && before.1.as_deref() == Some("s1") && before.2.is_none());
        hub.store
            .with_immediate(|tx| {
                tx.execute_batch(
                    "CREATE TEMP TRIGGER reject_box_write BEFORE INSERT ON kv WHEN NEW.k = 'work.b1'
                     BEGIN SELECT RAISE(ABORT, 'synthetic box write failure'); END;",
                )?;
                Ok(())
            })
            .expect("inject the box write failure");

        let error = bring_back(&hub, "b1", "t1").expect_err("the box write was rejected");
        assert!(format!("{error:#}").contains("synthetic box write failure"), "{error:#}");
        assert_eq!(state(), before, "archive row, parked session, active thread, box and revision roll back together");

        hub.store
            .with_immediate(|tx| {
                tx.execute_batch("DROP TRIGGER reject_box_write")?;
                Ok(())
            })
            .expect("allow the box write again");
        bring_back(&hub, "b1", "t1").expect("retry");
        bring_back(&hub, "b1", "t1").expect("already restored");
        let (archived, parked, active, _, _) = state();
        assert_eq!((archived, parked, active), (None, None, Some(Some("s1".into()))));
        assert_eq!(tasks::load(&hub.store, "b1").iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t1"]);
    }

    #[tokio::test]
    async fn pruning_before_restore_leaves_the_box_untouched() {
        let hub = ended_thread(40);
        super::super::age(&hub, "b1");
        hub.store.kv_delete("work.b1").expect("no live box");

        set_keep_days(&hub, 30).expect("expire the task");
        assert!(hub.store.archived_task("b1", "t1").expect("archive read").is_none());
        assert!(hub.store.parked_thread(THREAD).expect("parked thread read").is_none());
        assert!(hub.store.history(THREAD, i64::MAX, 10).expect("transcript read").is_empty());

        bring_back(&hub, "b1", "t1").expect("a missing task is a no-op");
        assert_eq!(hub.store.kv_read("work.b1").expect("box read"), None);
        let error = super::super::drop_task(&hub, "b1", "t1").expect_err("the task is still missing");
        assert_eq!(error.to_string(), "no such task");
        assert_eq!(hub.store.kv_read("work.b1").expect("box read"), None);
    }

    #[tokio::test]
    async fn an_archived_task_can_be_removed() {
        let hub = ended_thread(10);
        super::super::age(&hub, "b1");
        super::super::drop_task(&hub, "b1", "t1").expect("dropped");
        assert_eq!(tasks::load(&hub.store, "b1").len(), 0);
        assert!(hub.store.archived_task("b1", "t1").expect("read").is_none());
        assert_eq!(older(&hub, None, None).expect("a page")["threads"], json!([]));
    }

    #[test]
    fn a_page_never_splits_threads_that_ended_at_once() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let at = now_ms() - 10 * DAY_MS;
        let ended: Vec<Value> = (0..PAGE + 2)
            .map(|n| {
                json!({"id": format!("t{n}"), "title": "x", "brief": "x", "status": "stopped", "order": 0,
                "createdAt": 0, "endedAt": at, "source": {"kind": "user"}})
            })
            .collect();
        hub.store.kv_set("work.b1", &Value::from(ended).to_string()).expect("a box");
        super::super::age(&hub, "b1");
        let page = older(&hub, None, None).expect("a page");
        assert_eq!(page["threads"].as_array().map(Vec::len), Some(PAGE + 2), "every one that ended then");
        assert_eq!(older(&hub, None, Some(at)).expect("the next page")["threads"], json!([]));
    }

    #[test]
    fn past_tasks_of_an_older_host_move_in_and_only_those_that_still_open_list() {
        let hub = ended_thread(1);
        let past = |id: &str, thread: &str| {
            json!({"id": id, "title": id, "brief": "x", "status": "done", "order": 0, "createdAt": 0,
                "endedAt": now_ms() - 10 * DAY_MS, "thread": thread, "source": {"kind": "user"}})
        };
        let old = json!([past("p1", THREAD), past("p2", "thread-gone")]);
        hub.store.kv_set(&format!("{OLD_PAST}b1"), &old.to_string()).expect("past tasks");
        move_old_past(&hub);
        assert!(hub.store.bot(THREAD).expect("read").is_some(), "the box's task still names its thread");
        let page = older(&hub, None, None).expect("a page");
        let ids: Vec<&str> =
            page["threads"].as_array().into_iter().flatten().filter_map(|t| t["id"].as_str()).collect();
        assert_eq!(ids, ["t1", "p1"], "the box's own, then the one whose thread is still here");
    }

    #[tokio::test]
    async fn a_deleted_bots_old_threads_go_with_it() {
        let hub = ended_thread(10);
        super::super::age(&hub, "b1");
        hub.delete_bot("b1").expect("deleted");
        assert!(hub.store.parked_thread(THREAD).expect("read").is_none());
        assert_eq!(hub.store.archived_before(None, i64::MAX, 10).expect("read").len(), 0);
        assert_eq!(hub.store.history(THREAD, i64::MAX, 10).expect("read").len(), 0);
    }

    #[tokio::test]
    async fn an_explicit_bot_deletion_failure_does_not_count_as_expiry() {
        let hub = ended_thread(40);
        super::super::age(&hub, "b1");
        reject_transcript_delete(&hub);
        hub.delete_bot("b1").expect("the bot was deleted");
        assert!(hub.store.bot(THREAD).expect("read").is_some_and(|row| !row.deleted), "unparked but not deleted");
        assert_eq!(hub.store.history(THREAD, i64::MAX, 10).expect("read").len(), 1);
        assert!(analytics::tests::drained(&hub).iter().all(|event| event["event"] != "thread_expiry_failed"));
    }

    #[tokio::test]
    async fn prune_keeps_threads_with_unreadable_tasks_until_they_can_be_read() {
        use crate::LockExt;
        use std::sync::Mutex;

        const MIXED: &str = "thread-mixed";
        const EXPIRED: &str = "thread-expired";
        const BODY: &str = "synthetic private task body";
        const DETAIL: &str = "synthetic private task decoder detail";

        #[derive(Clone, Default)]
        struct Log(Arc<Mutex<Vec<u8>>>);

        impl std::io::Write for Log {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.locked().extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let hub = ended_thread(40);
        hub.store.set_session(THREAD, Some("original-session")).expect("a session");
        let template = tasks::load(&hub.store, "b1").pop().expect("an ended task");
        super::super::age(&hub, "b1");
        for (thread, ids) in [(MIXED, &["mixed-good", "mixed-bad"][..]), (EXPIRED, &["expired-good"][..])] {
            let cfg = BotConfig { thread_of: Some("b1".into()), ..bot(thread, "Mika", "/tmp/work") };
            hub.store.save_bot(&cfg).expect("saved");
            hub.store.set_session(thread, Some(thread)).expect("a session");
            hub.store.insert_entry(&Lane::main(thread), EntryKind::Agent, 1, &json!({"text": BODY})).expect("a step");
            let tasks = ids
                .iter()
                .map(|id| Task {
                    id: (*id).into(),
                    title: BODY.into(),
                    thread: Some(thread.into()),
                    ..template.clone()
                })
                .collect::<Vec<_>>();
            put(&hub, "b1", &tasks, &[]).expect("archived");
        }
        let threadless = Task { id: "threadless-bad".into(), thread: None, ..template };
        put(&hub, "b1", &[threadless], &[]).expect("archived without a thread");
        hub.store.kv_set(KEEP_DAYS, "30").expect("expire old threads");
        let archived = |task| hub.store.archived_task("b1", task).expect("archive read");
        let kept = ["t1", "mixed-good", "mixed-bad", "threadless-bad"];
        let originals = kept.map(|id| archived(id).expect("an archived task"));

        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move || writer.clone()).finish();
        assert!(tracing::subscriber::with_default(subscriber, || {
            delete_old_with(&hub, |data| {
                let task: Task = serde_json::from_str(data)?;
                if ["t1", "mixed-bad", "threadless-bad"].contains(&task.id.as_str()) {
                    return Err(serde::de::Error::custom(DETAIL));
                }
                Ok(task)
            })
        }));

        let log = String::from_utf8(log.0.locked().clone()).expect("log");
        assert!(!log.contains(BODY) && !log.contains(DETAIL));
        let warnings = log.lines().filter(|line| {
            line.contains("couldn't read an expired archived task") && line.contains("category=\"decode\"")
        });
        assert_eq!(warnings.count(), 3);
        assert_eq!(kept.map(archived), originals.map(Some));
        let history = |id| hub.store.history(id, i64::MAX, 10).expect("transcript read");
        for id in [THREAD, MIXED] {
            assert!(hub.store.parked_thread(id).expect("valid configuration").is_some());
            assert!(hub.store.bot(id).expect("bot read").is_none());
            assert_eq!(history(id).len(), 1);
        }
        assert!(archived("expired-good").is_none());
        assert!(hub.store.parked_thread(EXPIRED).expect("parked read").is_none());
        assert!(history(EXPIRED).is_empty());

        bring_back(&hub, "b1", "t1").expect("restore after a transient failure");
        let restored = hub.store.bot(THREAD).expect("bot read").expect("restored thread");
        assert_eq!(restored.session_id.as_deref(), Some("original-session"));
        prune(&hub);
        assert_eq!(kept.map(archived), [None, None, None, None]);
        assert!(hub.store.parked_thread(MIXED).expect("parked read").is_none());
        assert!(history(MIXED).is_empty());
        assert_eq!(history(THREAD).len(), 1);
    }
}
