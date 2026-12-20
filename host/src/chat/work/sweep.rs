//! The hourly look at a box that still holds work, for what no event said: a dispatcher pass that couldn't save,
//! a thread whose end never arrived. It runs in the host alone and wakes no agent unless something is lost.

use super::dispatch::{self, Standing, ThreadState};
use super::worktree;
use super::{Failure, Outcome, Status, close, end_claimed, tasks};
use crate::LockExt;
use crate::analytics::errors::host_error;
use crate::hub::Hub;
use crate::store::BotConfig;
use std::sync::Arc;
use std::time::Duration;

/// How long after the last look at a box the next one comes, while the box holds work.
const EVERY: Duration = Duration::from_hours(1);
/// Why a task whose thread is gone, and that already started again once, didn't finish.
pub const LOST: &str = "its agent stopped without finishing";

/// Sets `bot`'s next look, or none once its box holds nothing waiting or working and keeps no worktree the user may
/// still merge. Called after every dispatcher pass, so the hour counts from the last time anything happened.
pub(super) fn arm(hub: &Arc<Hub>, bot: &str) {
    let mut sweeps = hub.work.sweeps.locked();
    if let Some(old) = sweeps.remove(bot) {
        old.abort();
    }
    let tasks = tasks::load(&hub.store, bot);
    if tasks.iter().all(|i| i.status.ended()) && !worktree::any_kept(&tasks) {
        return;
    }
    // Unit tests drive the dispatcher without a runtime: they have no later.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let (hub, bot) = (Arc::downgrade(hub), bot.to_owned());
    let look = runtime.spawn({
        let bot = bot.clone();
        async move {
            tokio::time::sleep(EVERY).await;
            if let Some(hub) = hub.upgrade() {
                sweep(&hub, &bot);
            }
        }
    });
    sweeps.insert(bot, look);
}

/// Looks `bot`'s box over: a working task whose thread runs no turn waits again once, then fails (as after a host
/// restart), a kept worktree goes once the user merged it, and the dispatcher takes a pass, which sets the next look
/// if work is left.
pub(super) fn sweep(hub: &Arc<Hub>, bot: &str) {
    let Some(cfg) = hub.store.bot(bot).ok().flatten().filter(|row| !row.deleted).map(|row| row.config) else { return };
    let late = overlooked(hub, &cfg);
    if late > 0 {
        tracing::warn!(bot, late, "work that could start waited for the hourly look");
        crate::analytics::work_started_late(hub, late);
    }
    let lost = tasks::change(hub, bot, |tasks| {
        let kept = worktree::kept(tasks);
        // A report the host asked for has its own deadline (`watch`), whatever runs.
        let threads: Vec<String> = tasks
            .iter()
            .filter(|i| i.status == Status::Working && i.settling.is_none())
            .filter_map(|task| task.thread.as_ref().filter(|thread| is_lost(hub, task, thread)).cloned())
            .collect();
        let failed = threads
            .iter()
            .filter_map(|thread| {
                tracing::warn!(bot, thread, "a thread stopped without ending its task");
                super::phase::invalid(hub, thread, "sweep");
                end_claimed(tasks, thread, Outcome::Failed(Failure::Lost, LOST.into()))
            })
            .collect::<Vec<_>>();
        Ok((failed, kept))
    });
    match lost {
        Ok((failed, kept)) => {
            for over in failed {
                close(hub, bot, over, |_| {});
            }
            for (task, worktree) in kept {
                let owner = bot.to_owned();
                worktree::settle_then(hub, bot, &task, worktree, None, move |hub| dispatch::dispatch(hub, &owner));
            }
        }
        Err(error) => host_error!(hub, "couldn't look a bot's work over", error: &error, bot),
    }
    dispatch::dispatch(hub, bot);
}

/// How many of `bot`'s waiting tasks could start now. The pass at the end of the turn they waited for should have
/// started them: it missed them, a bug. One held back for usage only waited for the limit to reset.
fn overlooked(hub: &Hub, cfg: &BotConfig) -> usize {
    let tasks = tasks::load(&hub.store, &cfg.id);
    let usage = |id: &str| tasks.iter().any(|i| i.id == id && i.usage_held);
    let could = |standing: &Standing| !matches!(standing, Standing::Wait(_));
    dispatch::standings_now(hub, cfg, &tasks).iter().filter(|(id, standing)| could(standing) && !usage(id)).count()
}

/// Whether nothing of `thread` runs: no turn of its (however long and quiet a running one is), none its actor is
/// about to resume, none about to start for what the user wrote to its thread (a task they just reopened), and it
/// waits for no answer (its chat's, another thread's).
fn is_lost(hub: &Hub, task: &tasks::Task, thread: &str) -> bool {
    !(matches!(dispatch::thread_state(hub, thread, None), ThreadState::Busy)
        || (hub.has_actor(thread) && hub.runtime(thread).pending_report.is_some_and(|report| report.matches(task)))
        || crate::agent::bot::resumable(&hub.store, thread)
        || super::thread::unheard(&hub.store, thread)
        || super::ask_chat::waits(hub, thread))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use serde_json::json;

    #[test]
    fn work_the_look_finds_ready_to_start_was_overlooked_unless_it_waited_for_usage() {
        let hub = hub();
        let cfg = bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&cfg).expect("saved");
        let save = |held: bool| {
            let task = json!({"id": "i1", "title": "Work", "brief": "x", "status": "waiting", "order": 1,
                "createdAt": 0, "usageHeld": held});
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        };
        save(true);
        assert_eq!(overlooked(&hub, &cfg), 0);
        save(false);
        assert_eq!(overlooked(&hub, &cfg), 1);
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        assert_eq!(overlooked(&hub, &cfg), 0, "it waits for the chat's turn");
    }

    #[test]
    fn a_working_task_whose_thread_is_gone_waits_again_once_then_fails() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        // The bot's own turn runs, so the dispatcher starts nothing here: only the look itself is under test.
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");

        sweep(&hub, "b1");
        let task = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((task.status, task.thread, task.restarted), (Status::Waiting, None, true));

        let again = json!({"id": "i1", "title": "Work", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-2", "restarted": true});
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([again]).to_string()).expect("saved");
        sweep(&hub, "b1");
        let task = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((task.status, task.result.as_deref()), (Status::Failed, Some(LOST)));
        // Nothing left to look at: no next look is set.
        arm(&hub, "b1");
        assert!(hub.work.sweeps.locked().is_empty());
    }

    #[test]
    fn a_thread_asked_for_its_report_is_not_lost() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        let asked = json!({"id": "i1", "title": "Work", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "settling": {"at": 0, "why": "no_text"}});
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([asked]).to_string()).expect("saved");
        sweep(&hub, "b1");
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Working, "its deadline is the watchdog's");
    }

    #[tokio::test]
    async fn a_box_that_keeps_a_worktree_is_looked_at_again() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let worktree = json!({"branch": "codync/t", "path": "/w", "cwd": "/w", "base": "abc", "left": "kept"});
        let ended = json!({"id": "i1", "title": "Work", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
            "worktree": worktree});
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([ended]).to_string()).expect("saved");
        arm(&hub, "b1");
        assert!(hub.work.sweeps.locked().contains_key("b1"), "the user may still merge it");
    }

    #[test]
    fn a_task_the_user_just_wrote_to_is_not_lost_before_its_turn_begins() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let thread = crate::store::Lane::main("thread-1");
        let queued = json!({"text": "one more thing", "status": "queued"});
        hub.store.insert_entry(&thread, crate::store::EntryKind::User, 1, &queued).expect("a message");

        sweep(&hub, "b1");
        let task = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((task.status, task.restarted), (Status::Working, false), "its turn is about to start");
    }
}
