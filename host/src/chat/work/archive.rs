//! Older threads ([older threads](../../../../docs/features/work.md#older-threads)): a box is read whole on every
//! change, so a task leaves it a week after it ended ([`super::KEEP_MS`]) for the archive, and its thread bot, once no
//! task in the box names it, is parked out of `bots`: the transcript, session and folder stay, so the thread still
//! opens, and a message reopens it as before. `threadKeepDays` (kv, the user's choice; none: [`DEFAULT_DAYS`]) deletes a
//! thread that many days after it last ended, with its transcript and own folder; a stored 0 keeps threads for good.
//! The chats that stay let go of what they keep whole of a step (`store::step_texts`) at the same age.

use super::tasks::{self, Task};
use crate::analytics::errors::host_error;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{Archived, BotConfig, Store, now_ms};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;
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
            let data = serde_json::to_string(&Task { report: None, earlier: Vec::new(), ..task.clone() }).ok()?;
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
    if tasks::load(&hub.store, bot).iter().any(|i| i.id == id) {
        return Ok(());
    }
    // Under the box's lock: the dispatcher never sees the thread back without the task that names it, and the task
    // leaves the archive only on its way into the box.
    tasks::change(hub, bot, |tasks| {
        if tasks.iter().any(|i| i.id == id) {
            return Ok(());
        }
        let Some(data) = hub.store.archived_task(bot, id)? else { return Ok(()) };
        let mut task: Task = serde_json::from_str(&data)?;
        let thread = task.thread.clone();
        if let Some(thread) = &thread {
            hub.store.unpark_thread(thread)?;
            // What the thread keeps of its own as it last had it, not as this task left it: the user may have changed
            // it since (`setThreadOptions` changes the tasks in the box only).
            if let Some(own) = latest_own(&hub.store, bot, tasks, thread) {
                task.setup.keep_own(own);
            }
        }
        hub.store.unarchive_task(bot, id)?;
        tasks.push(task);
        // As its bot is now: no change of the bot's reached it while it was parked.
        if let Some(thread) = &thread {
            super::follow_now(hub, bot, tasks, thread);
        }
        Ok(())
    })
}

/// What `thread` last kept of its own: as its tasks in the box keep it, else as its newest archived task did.
fn latest_own(store: &Store, bot: &str, tasks: &[Task], thread: &str) -> Option<tasks::Own> {
    if tasks.iter().any(|t| t.thread.as_deref() == Some(thread)) {
        return Some(tasks::own_of(tasks, thread));
    }
    last_of(store, bot, thread).map(|last| tasks::own_of(std::slice::from_ref(&last), thread))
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

/// `bot`'s task `id`, in its box or the archive.
pub(super) fn find(store: &Store, bot: &str, id: &str) -> Option<Task> {
    tasks::load(store, bot).into_iter().find(|t| t.id == id).or_else(|| task(store, bot, id))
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
    let deleted = hub.store.unpark_thread(id).and_then(|_| hub.delete_bot(id));
    if let Err(error) = deleted {
        tracing::warn!(thread = id, error = format!("{error:#}"), "couldn't remove an old thread");
    }
}

/// The threads that last ended longer ago than the user keeps them go, and apps connected list theirs again.
pub fn prune(hub: &Arc<Hub>) {
    if delete_old(hub) {
        announce(hub);
    }
}

/// The threads that last ended longer ago than the user keeps them go, with their transcripts and own folders, and the
/// whole texts of steps as old in the chats that stay; whether any thread went.
fn delete_old(hub: &Arc<Hub>) -> bool {
    let chosen = chosen_days(&hub.store);
    let days = chosen.unwrap_or(DEFAULT_DAYS);
    if days == 0 {
        return false;
    }
    let before = now_ms() - i64::from(days) * DAY_MS;
    if let Err(error) = hub.store.drop_step_texts_before(before) {
        host_error!(hub, "couldn't delete old steps' whole texts", error: &error);
    }
    let old = match hub.store.drop_archived_before(before) {
        Ok(old) => old,
        Err(error) => {
            host_error!(hub, "couldn't delete old threads", error: &error);
            return false;
        }
    };
    if old.is_empty() {
        return false;
    }
    let old = keep_plans_for_work(hub, old);
    if old.is_empty() {
        return false;
    }
    let tasks: Vec<Task> = old.iter().filter_map(|a| read(&a.data)).collect();
    super::plain::forget_folders(&tasks);
    super::plan::forget(&tasks);
    super::worktree::leave(Some(hub), &tasks);
    let threads: BTreeSet<&str> = tasks.iter().filter_map(|t| t.thread.as_deref()).collect();
    for thread in threads {
        // A thread that worked a later task stays with it.
        if !hub.store.thread_archived(thread).unwrap_or(true) && hub.store.bot(thread).ok().flatten().is_none() {
            delete_parked(hub, thread);
        }
    }
    let count = tasks.len();
    tracing::info!(count, days, "deleted old threads");
    let properties = json!({"count": count, "days": days, "default": chosen.is_none()});
    analytics::capture(hub, Event::ThreadsDeleted, properties.as_object().cloned().unwrap_or_default());
    true
}

/// Of `old`, the tasks to delete: a plan whose work still exists (in its bot's box or archive) goes back to the
/// archive, kept as long as that work is.
fn keep_plans_for_work(hub: &Hub, old: Vec<Archived>) -> Vec<Archived> {
    let mut gone = Vec::new();
    for archived in old {
        let plan = read(&archived.data);
        let exists = |id: &str| {
            tasks::load(&hub.store, &archived.bot).iter().any(|t| t.id == id)
                || task(&hub.store, &archived.bot, id).is_some()
        };
        match plan.filter(|t| super::plan::kept_for_work(t, exists)) {
            Some(plan) => {
                let row =
                    (plan.id.clone(), plan.thread.clone(), plan.ended_at.unwrap_or_else(now_ms), archived.data.clone());
                if let Err(error) = hub.store.archive_tasks(&archived.bot, &[row]) {
                    tracing::warn!(task = plan.id, error = format!("{error:#}"), "couldn't keep a plan for its work");
                    gone.push(archived);
                }
            }
            None => gone.push(archived),
        }
    }
    gone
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
            let on = thread.as_ref().map(|c| tasks::runs(hub, c));
            let context = task.thread.as_deref().and_then(|id| super::context_use::wire(&hub.store, id));
            let status = task.status;
            let own_approval = tasks::keeps_own(&task, &own);
            let runs_on = on.as_ref().map(|on| on.agent.clone());
            let plan = super::plan::row_fields(&hub.store, &task, status);
            let mut row = tasks::row(&task, status, "", None, false, thread.as_ref().map(|c| &c.cwd), runs_on);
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
    use crate::store::rounds::Levels;
    use crate::store::{Entry, EntryKind, Lane, StepPart, StepText};

    const THREAD: &str = "thread-old";

    /// Bot `b1` with one thread the user started, ended `days` ago, whose transcript holds one step.
    fn ended_thread(days: i64) -> Arc<Hub> {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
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

    /// Its side session finds an ended thread that was asked something where it is: it goes to the archive once that is
    /// answered.
    #[test]
    fn an_old_thread_leaves_the_box_only_once_it_answered_what_it_was_asked() {
        let hub = ended_thread(10);
        crate::chat::rounds::put_asked(&hub, "q", THREAD, now_ms());
        let boxed = || {
            super::super::age(&hub, "b1");
            (tasks::load(&hub.store, "b1").len(), hub.store.parked_thread(THREAD).expect("read").is_none())
        };
        assert_eq!(boxed(), (1, true), "its side session still answers");
        let yes = crate::chat::rounds::End::Answered { text: "yes".into(), held: Levels::default(), shown: false };
        assert!(crate::chat::rounds::end(&hub, "q", &yes));
        assert_eq!(boxed(), (0, false));
        assert!(hub.store.archived_task("b1", "t1").expect("read").is_some());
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
        let data = crate::chat::decision::card(
            "Which branch?",
            &["main".into(), "dev".into()],
            None,
            crate::chat::decision::Answers::OptionsOnly,
        );
        // Its turn is over and its actor stopped with it, so no runtime says that it waits.
        hub.add_entry(&Lane::main(THREAD), EntryKind::Notice, 1, &data).expect("a card");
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
            let bypass = BotConfig { mode: Some("bypassPermissions".into()), ..bot("b1", "Mika", "/nowhere") };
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
        let moved =
            BotConfig { login_profile: Some("p1".into()), fallbacks: vec![codex], ..bot("b1", "Mika", "/nowhere") };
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

    /// A chat that is never deleted keeps what a step left out of its entry as long as a thread is kept: then the
    /// entry alone is left. A thread's goes when the thread does.
    #[tokio::test]
    async fn a_chat_that_stays_lets_go_of_whole_step_texts_as_old_as_the_threads_that_go() {
        let hub = ended_thread(10);
        let step = |chat: &str, days: i64| {
            let data = json!({"title": "cargo test", "output": "its start"});
            let step = hub.store.insert_entry(&Lane::main(chat), EntryKind::Tool, 1, &data).expect("a step");
            hub.store.backdate_entry(&step.id, now_ms() - days * DAY_MS);
            let whole = StepText { text: "its start and its end".into(), left_out: 0 };
            hub.store.set_step_text(step.seq, StepPart::Output, Some(&whole)).expect("kept");
            step
        };
        let (old, newer) = (step("b1", 40), step("b1", 20));
        let (group, thread) = (step("groupchat-g-b1", 40), step(THREAD, 40));
        let kept = |step: &Entry| hub.store.step_text(step.seq, StepPart::Output).is_some();
        set_keep_days(&hub, 0).expect("forever");
        prune(&hub);
        assert!([&old, &newer, &group, &thread].into_iter().all(kept), "kept for good");

        set_keep_days(&hub, 30).expect("set");
        assert_eq!([&old, &newer, &group, &thread].map(kept), [false, true, false, true]);
        assert_eq!(hub.store.entry(&old.id).expect("its entry stays").data["output"], "its start");

        super::super::age(&hub, "b1");
        set_keep_days(&hub, 7).expect("set");
        assert!(!kept(&thread), "gone with its thread");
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
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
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
}
