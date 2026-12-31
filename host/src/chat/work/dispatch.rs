//! The dispatcher: which waiting task a thread takes next, which thread ends, and why a task still waits.

use super::sources::{self, Begin};
use super::tasks::{self, Kind, Setup, Source, Status, Task};
use super::worktree::{self, Left, Place, Worktree};
use super::{Outcome, finished, of, prompts};
use crate::LockExt;
use crate::agent::fallback;
use crate::analytics::errors::host_error;
use crate::chat::group::chats;
use crate::chat::team::{conclusion, conversation};
use crate::hub::{BotStatus, Hub};
use crate::store::rounds::records::of_work;
use crate::store::{BotConfig, THREAD_PREFIX, now_ms};
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

/// What a bot's waiting tasks can count on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Capacity {
    /// New threads the bot may start now, under its ceiling.
    pub free: usize,
    /// The bot's threads at work, those waiting on the user included.
    pub running: usize,
    /// The bot's agent is near its usage limit and the bot slows down there (`slowNearLimit`): one thread at a time.
    pub near_limit: bool,
    /// The bot's own turn is over. A task the turn adds starts once it ends, since stopping that turn drops the task.
    pub chat_free: bool,
}

/// A thread bot, to a task that follows one of its tasks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ThreadState {
    /// Its actor doesn't run: it ended, or was deleted.
    Gone,
    /// A turn of its runs.
    Busy,
    Idle,
}

/// Why a task waits (`work[].wait`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Wait {
    /// It starts when a thread is free, or it can't start yet (`dispatch::held`) and takes no place meanwhile.
    Next,
    /// So many tasks are ahead of it.
    Behind { ahead: usize },
    /// It follows a task that isn't finished.
    After,
    /// It would start now, but the agent is near its usage limit and the bot slows down there (`slowNearLimit`). Its
    /// row names the agent ([`guarded_agent`], `wait.agent`).
    Usage,
    /// Every agent of its thread's chain is out of usage: its turn goes out again at `at` (ms), when the first one's
    /// limit resets (`fallback::resend`).
    LimitReset { at: i64 },
}

/// Why `cfg`'s work waits near the usage limit and what the user can do about it, for the bot to pass on.
pub(super) fn usage_guard_note(cfg: &BotConfig) -> String {
    format!(
        "over {}% of a plan window, so the bot runs one thread at a time. Tell the user that is why work waits: they \
         can start a task anyway from its row, or turn off Slow down near usage limit in your Settings to run up to \
         Threads at once.",
        cfg.slow_near_limit_percent
    )
}

/// What the dispatcher does with a waiting task now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Standing {
    /// The thread of the task it follows takes it, in the same session.
    Join(String),
    /// The thread it has takes it up again.
    Again,
    /// A new thread starts for it.
    Start,
    Wait(Wait),
}

enum Follows<'a> {
    /// An ordinary task: it follows nothing, or what it followed is gone, failed or was stopped.
    Nothing,
    /// What it follows isn't finished, or that thread is on another task.
    Unfinished,
    Thread(&'a str),
}

fn follows<'a>(tasks: &'a [Task], task: &Task, thread: &impl Fn(&str) -> ThreadState) -> Follows<'a> {
    let Some(before) = task.after.as_deref().and_then(|id| tasks.iter().find(|i| i.id == id)) else {
        return Follows::Nothing;
    };
    match (before.status, before.thread.as_deref()) {
        (Status::Waiting | Status::Working | Status::NeedsYou, _) => Follows::Unfinished,
        (Status::Done, Some(id)) if tasks::of_thread(tasks, id).is_some() => Follows::Unfinished,
        (Status::Done, Some(id)) => match thread(id) {
            ThreadState::Idle => Follows::Thread(id),
            ThreadState::Busy => Follows::Unfinished,
            ThreadState::Gone => Follows::Nothing,
        },
        _ => Follows::Nothing,
    }
}

/// Where each waiting task of `tasks` stands, lowest `order` first. Tasks that follow a finished one go to its
/// thread first: that thread already runs. A `held` task can't start whatever is free, so it waits without taking a
/// place the tasks behind it could use.
pub(super) fn standings(
    tasks: &[Task],
    capacity: &Capacity,
    thread: impl Fn(&str) -> ThreadState,
    held: impl Fn(&Task) -> bool,
) -> Vec<(String, Standing)> {
    let mut waiting: Vec<&Task> = tasks.iter().filter(|i| i.status == Status::Waiting).collect();
    waiting.sort_by_key(|i| i.order);
    let (mut free, mut running) = (capacity.free, capacity.running);
    let mut taken: Vec<&str> = Vec::new();
    // Tasks that would go on in their thread but find every seat taken: first in line for the next one.
    let mut ahead = 0;
    let mut found: Vec<Option<Standing>> = waiting
        .iter()
        .map(|task| {
            if held(task) {
                return Some(Standing::Wait(Wait::Next));
            }
            // It goes on in the thread it has: a place in line as any task's, once nothing else runs there.
            if let Some(own) = task.thread.as_deref() {
                let other = tasks::of_thread(tasks, own).is_some();
                return match thread(own) {
                    _ if other => Some(Standing::Wait(Wait::After)),
                    ThreadState::Busy => Some(Standing::Wait(Wait::Next)),
                    ThreadState::Idle | ThreadState::Gone => None,
                };
            }
            match follows(tasks, task, &thread) {
                Follows::Nothing => None,
                Follows::Thread(id) if !taken.contains(&id) => {
                    taken.push(id);
                    // Its thread is idle: going on there takes a seat as a new thread would.
                    if free == 0 && task.source.seated() {
                        return Some(in_line(&mut ahead));
                    }
                    free = free.saturating_sub(1);
                    running += 1;
                    Some(Standing::Join(id.to_owned()))
                }
                Follows::Thread(_) | Follows::Unfinished => Some(Standing::Wait(Wait::After)),
            }
        })
        .collect();
    for (task, standing) in waiting.iter().zip(found.iter_mut()).filter(|(_, s)| s.is_none()) {
        // The user started it by hand: it starts now, past the bot's ceiling and its own turn. One added from a group
        // doesn't wait for the bot's own turn either: that chat isn't the one it reports to.
        // Nor does one that goes on: stopping that turn takes back only what the turn added.
        let user = task.source.is_user();
        let own = task.thread.as_deref();
        let chat_busy = !capacity.chat_free && task.chat.is_own() && own.is_none();
        if own.is_some_and(|own| taken.contains(&own)) {
            *standing = Some(Standing::Wait(Wait::After));
            continue;
        }
        *standing = Some(if !user && (free == 0 || chat_busy) {
            in_line(&mut ahead)
        } else if capacity.near_limit && running > 0 && !task.past_limit {
            // Only one that would start now waits for usage: one that waits for a seat waits for that.
            Standing::Wait(Wait::Usage)
        } else {
            if !user {
                free -= 1;
            }
            running += 1;
            taken.extend(own);
            if own.is_some() { Standing::Again } else { Standing::Start }
        });
    }
    waiting.iter().zip(found).filter_map(|(task, standing)| Some((task.id.clone(), standing?))).collect()
}

/// A task that waits for a seat behind the `ahead` tasks before it in line, which it joins.
fn in_line(ahead: &mut usize) -> Standing {
    *ahead += 1;
    Standing::Wait(if *ahead == 1 { Wait::Next } else { Wait::Behind { ahead: *ahead - 1 } })
}

/// Whether waiting `task` can't start now: its source holds it, or the worktree it had is still being looked over or
/// removed.
pub(super) fn held(hub: &Hub, task: &Task) -> bool {
    sources::held(hub, task)
        || task.worktree.as_ref().is_some_and(|w| matches!(w.left, Left::Settling | Left::Removing))
}

/// Whether the turn `id`'s status still shows has ended: `over`'s, whose end this pass looks from, or one whose own
/// pass went before ([`Hub::mark_turn_ended`]). A turn's pass comes before its status changes, so two turns that end at once would each
/// find the other's still running, and neither would start what waits.
fn turn_ended(hub: &Hub, id: &str, over: Option<&str>) -> bool {
    over == Some(id) || hub.runtime(id).turn_ended()
}

/// Whether a turn of `id` runs. `over`: the actor whose turn is ending as this is asked.
fn turn_runs(hub: &Hub, id: &str, over: Option<&str>) -> bool {
    !turn_ended(hub, id, over) && matches!(hub.runtime(id).status, BotStatus::Working | BotStatus::NeedsYou)
}

/// A thread busy with its agent's background work is busy with its task, which waits on it (`Outcome::Waiting`); one
/// with no task ends with that work all the same.
pub(super) fn thread_state(hub: &Hub, thread: &str, over: Option<&str>) -> ThreadState {
    if !hub.has_actor(thread) {
        ThreadState::Gone
    } else if turn_runs(hub, thread, over) || !hub.runtime(thread).background.is_empty() {
        ThreadState::Busy
    } else {
        ThreadState::Idle
    }
}

/// Whether a side session of `thread` is at work, which works where that thread does. `over`: as [`turn_runs`] has it.
pub(super) fn sides_work(hub: &Hub, thread: &str, over: Option<&str>) -> bool {
    let works = |page: String| thread_state(hub, &chats::id(&page, thread), over) == ThreadState::Busy;
    conversation::of(&hub.store, thread).into_iter().any(works)
}

/// What `cfg`'s waiting tasks can count on now. `tasks`: its box.
pub(super) fn capacity(hub: &Hub, cfg: &BotConfig, tasks: &[Task], over: Option<&str>) -> Capacity {
    let stopping = stopping(hub, cfg, tasks, over);
    let running = at_work(hub, tasks, over).count() + stopping;
    let free = seats_left(cfg, in_seats(hub, tasks, over) + stopping);
    // A turn the last host process left cut off is resumed by the bot's actor: it runs, though nothing says so yet.
    // A card left open past the chat's turn runs nothing.
    let chat_free = turn_ended(hub, &cfg.id, over)
        || !(hub.runtime(&cfg.id).turn_runs() || crate::agent::bot::resumable(&hub.store, &cfg.id));
    let near_limit =
        cfg.slow_near_limit && crate::usage::above(hub, &starts_on(hub, cfg), f64::from(cfg.slow_near_limit_percent));
    Capacity { free, running, near_limit, chat_free }
}

/// Where each waiting task of `cfg`'s box `tasks` stands now.
pub(super) fn standings_now(hub: &Hub, cfg: &BotConfig, tasks: &[Task]) -> Vec<(String, Standing)> {
    let capacity = capacity(hub, cfg, tasks, None);
    standings(tasks, &capacity, |thread| thread_state(hub, thread, None), |task| held(hub, task))
}

/// The agent a new thread of `cfg`'s starts on, whose usage limit the guard watches: the threads' own (with Thread
/// settings on), past a resting one its fallback.
fn starts_on(hub: &Hub, cfg: &BotConfig) -> BotConfig {
    fallback::starting(&hub.store, &fallback::threads(cfg), now_ms())
}

/// The backend whose usage limit holds `cfg`'s work back, as a row (`wait.agent`), the bot's box lines and
/// `usage_guard` name it.
pub(super) fn guarded_agent(hub: &Hub, cfg: &BotConfig) -> String {
    starts_on(hub, cfg).backend
}

/// Whether `thread`, whose task works, has nothing to do until an answer comes. Its place is free meanwhile: what the
/// answer needs may be the work that waits for one. A thread waiting on the user (a card, a sign-in) keeps its place.
pub(super) fn only_waits(hub: &Hub, thread: &str, over: Option<&str>) -> bool {
    !matches!(thread_state(hub, thread, over), ThreadState::Busy)
        && !tasks::thread_asks_user(hub, thread)
        && !crate::agent::bot::resumable(&hub.store, thread)
        && !super::thread::unheard(&hub.store, thread)
        && crate::chat::rounds::waits(hub, thread)
}

/// The tasks of `tasks` whose threads are at work, not those that only wait for an answer.
pub(super) fn at_work<'a>(hub: &'a Hub, tasks: &'a [Task], over: Option<&'a str>) -> impl Iterator<Item = &'a Task> {
    let waits = move |task: &Task| task.thread.as_deref().is_some_and(|thread| only_waits(hub, thread, over));
    tasks.iter().filter(move |task| task.status == Status::Working && !waits(task))
}

/// How many of the bot's places under `maxThreads` `tasks` take: those at work, but for threads the user started.
pub(super) fn in_seats(hub: &Hub, tasks: &[Task], over: Option<&str>) -> usize {
    at_work(hub, tasks, over).filter(|task| task.source.seated()).count()
}

/// Something came for task `id` of `tasks`, which works. Where its thread only waited and others took its place since,
/// it is first in line for the next one: the thread is given that as it takes the work up again ([`go_on`]). Whether it is.
pub(super) fn back_in_line(hub: &Hub, cfg: &BotConfig, tasks: &mut [Task], id: &str) -> bool {
    let waits = |task: &Task| {
        let thread = task.thread.as_deref().filter(|_| task.id == id && task.status == Status::Working);
        task.source.seated() && thread.is_some_and(|thread| only_waits(hub, thread, None))
    };
    let Some(at) = tasks.iter().position(waits) else { return false };
    if seats_left(cfg, in_seats(hub, tasks, None) + stopping(hub, cfg, tasks, None)) > 0 {
        return false;
    }
    let front = tasks::front(tasks);
    let task = &mut tasks[at];
    (task.status, task.order, task.paused) = (Status::Waiting, front, true);
    let properties = json!({"agent": cfg.backend});
    let properties = properties.as_object().cloned().unwrap_or_default();
    crate::analytics::capture(hub, crate::analytics::Event::WorkWaitsForSeat, properties);
    true
}

/// `cfg`'s threads told to stop (their task stopped, gave way or was replaced) whose turn still runs: each still
/// works until it ends. `over`: the turn that just ended, which runs no more.
fn stopping(hub: &Hub, cfg: &BotConfig, tasks: &[Task], over: Option<&str>) -> usize {
    of(&hub.store, &cfg.id)
        .iter()
        .filter(|thread| tasks::of_thread(tasks, &thread.id).is_none() && turn_runs(hub, &thread.id, over))
        .count()
}

/// The seats under `cfg`'s ceiling with `taken` of them taken. No ceiling (`maxThreads` null): every waiting task may
/// start.
fn seats_left(cfg: &BotConfig, taken: usize) -> usize {
    cfg.max_threads.map_or(usize::MAX, |most| usize::from(most).saturating_sub(taken))
}

/// What the usage guard did (`usage_guard`'s `action`).
#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(super) enum GuardAction {
    /// A task first waits because the agent is near its usage limit.
    Held,
    /// The user started one anyway.
    StartedAnyway,
}

/// Counts `usage_guard`: what it did to one of `cfg`'s tasks, and on which agent, so a guard that holds work back
/// when the agent wasn't near its limit shows.
pub(super) fn usage_guard(hub: &Hub, cfg: &BotConfig, action: GuardAction) {
    let properties = json!({"action": action, "agent": guarded_agent(hub, cfg)});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::UsageGuard,
        properties.as_object().cloned().unwrap_or_default(),
    );
}

/// What a pass decided, done once the box is saved.
#[derive(Default)]
struct Plan {
    /// A new thread and the task it starts on.
    start: Vec<(BotConfig, Task)>,
    /// A thread and the task it takes next.
    join: Vec<(String, Task)>,
    /// A thread and the task it had, which it takes up again.
    again_in: Vec<(BotConfig, Task)>,
    /// Threads with no task left to work on: their actor stops, their transcript stays.
    end: Vec<String>,
    /// Thread bots no task names any more.
    delete: Vec<String>,
    /// A task left the box as it was about to start, so the next may start: another pass.
    again: bool,
    /// Worktrees of tasks that are over, which nothing works in any more: each goes if it is untouched.
    settle: Vec<(String, Worktree)>,
    /// Worktrees their thread removed meanwhile ([`worktree::hand_on`]): their dev servers end.
    gone: Vec<Worktree>,
}

/// Looks over `bot`'s box: waiting tasks go to threads where they can, threads with nothing left end. Run whenever the
/// box or one of its threads changes.
pub fn dispatch(hub: &Arc<Hub>, bot: &str) {
    run(hub, bot, None);
}

/// [`dispatch`], from the end of `over`'s turn (the bot's own, or one of its threads').
pub(super) fn run(hub: &Arc<Hub>, bot: &str, over: Option<&str>) {
    let Some(cfg) = hub.store.bot(bot).ok().flatten().filter(|r| !r.deleted).map(|r| r.config) else { return };
    let plan = match tasks::change(hub, bot, |tasks| plan(hub, &cfg, tasks, over)) {
        Ok(plan) => plan,
        Err(error) => {
            host_error!(hub, "couldn't look over a bot's work", error: &error, bot);
            // The hourly look tries again.
            super::sweep::arm(hub, bot);
            return;
        }
    };
    for (thread, task) in plan.start {
        begin(hub, bot, &thread, &task, true);
    }
    for (thread, task) in plan.join {
        if let Ok(Some(row)) = hub.store.bot(&thread) {
            begin(hub, bot, &row.config, &task, false);
        } else {
            host_error!(hub, "a thread that took more work is gone", thread);
        }
    }
    for (thread, task) in plan.again_in {
        // A run's time limit counts on, also where this host didn't start it.
        sources::watch(hub, bot, &thread.id, &task);
        go_on(hub, bot, &thread, &task.id);
    }
    for thread in plan.end {
        // Looked at again under the box's lock: a message the user wrote to its thread since reopened its task
        // (`thread::message`, which holds the lock from there to the actor).
        let _g = hub.work.boxes.locked();
        if !tasks::thread_works(&hub.store, bot, &thread) {
            hub.stop_actor(&thread);
        }
    }
    for thread in plan.delete {
        if let Err(error) = hub.delete_bot(&thread) {
            tracing::warn!(thread, error = format!("{error:#}"), "couldn't remove a thread");
        }
    }
    for gone in &plan.gone {
        worktree::end_servers_in(hub, gone);
    }
    for (task, left) in plan.settle {
        let bot = bot.to_owned();
        worktree::settle_then(hub, &bot.clone(), &task, left, Some(super::leftovers::When::TaskEnd), move |hub| {
            dispatch(hub, &bot);
        });
    }
    if plan.again {
        return run(hub, bot, over);
    }
    hub.emit_bot(bot);
    // What follows the bot from outside its chat counts it working while its box holds work.
    hub.outside_changed(bot);
    super::sweep::arm(hub, bot);
}

/// A task that goes on in a thread works in the project of the work before it there (`before`'s setup), and runs as
/// the user set that thread up (its agent, login, model, approvals, and the Fast mode and compaction picked in its model
/// panel), unless it was given its own: work that follows it keeps them too, the thread keeps what is its own once the
/// task it started with leaves the box (`tasks::own_of`), and the task tried again in a thread of its own still runs its
/// mode on the agent it is for.
/// A task that follows one but starts a thread of its own still goes on in that one's folder on another computer.
fn keep_remote(task: &mut Task, before: Option<&Setup>) {
    if task.setup.cwd.is_none() && task.setup.remote.is_none() {
        task.setup.remote = before.and_then(|b| b.remote.clone());
    }
}

fn keep_setup(task: &mut Task, before: Option<&Setup>) {
    let Some(before) = before else { return };
    let setup = &mut task.setup;
    // A folder on another computer, and the worktree made there, go on with it unless it names a folder of its own.
    if setup.cwd.is_none() && setup.remote.is_none() {
        setup.remote.clone_from(&before.remote);
    }
    if setup.cwd.is_none() {
        setup.cwd.clone_from(&before.cwd);
    }
    if setup.backend.is_none() && setup.login_profile.is_none() && setup.model.is_none() && setup.approval.is_none() {
        setup.backend.clone_from(&before.backend);
        setup.login_profile.clone_from(&before.login_profile);
        setup.model.clone_from(&before.model);
        setup.approval.clone_from(&before.approval);
        setup.fast_mode = setup.fast_mode.or(before.fast_mode);
        setup.compaction = setup.compaction.or(before.compaction);
    }
}

fn plan(hub: &Hub, cfg: &BotConfig, tasks: &mut Vec<Task>, over: Option<&str>) -> Result<Plan> {
    let mut plan = Plan::default();
    // A run whose routine was paused or deleted while it waited, a request the last host process took with it.
    tasks.retain(|i| i.status != Status::Waiting || !sources::withdrawn(hub, i));
    let capacity = capacity(hub, cfg, tasks, over);
    let seated = in_seats(hub, tasks, over);
    let standings = {
        let all: &[Task] = tasks;
        standings(
            all,
            &capacity,
            |thread| thread_state(hub, thread, over),
            |task| held(hub, task) || super::plan::held(all, task),
        )
    };
    for (id, standing) in standings {
        if standing == Standing::Wait(Wait::Usage)
            && let Some(task) = tasks.iter_mut().find(|i| i.id == id && !i.usage_held)
        {
            task.usage_held = true;
            usage_guard(hub, cfg, GuardAction::Held);
        }
        if matches!(standing, Standing::Wait(_)) {
            continue;
        }
        if standing == Standing::Again {
            let on = take_up_again(hub, cfg, tasks, &id)?;
            plan.again |= on.is_none();
            plan.again_in.extend(on);
            continue;
        }
        // What it follows began its thread's session, which it goes on in.
        let before = tasks.iter().find(|i| i.id == id).and_then(|i| i.after.clone());
        let before = before.and_then(|id| tasks.iter().position(|i| i.id == id));
        let began = before.is_some_and(|at| tasks[at].began);
        // The checkouts the bot's other threads work in now: a new one in the same checkout may get a worktree.
        let others = if matches!(standing, Standing::Join(_)) { Vec::new() } else { checkouts(hub, tasks, &id) };
        let Some(at) = tasks.iter().position(|i| i.id == id) else { continue };
        match sources::begin(hub, &cfg.id, &mut tasks[at])? {
            Begin::Go => {}
            // It became held in this pass (a run of its routine just began): another pass gives its place on.
            Begin::Later => {
                plan.again = true;
                continue;
            }
            Begin::Gone => {
                tasks.remove(at);
                plan.again = true;
                continue;
            }
        }
        // It goes on where the thread it joins works: a worktree that thread is in is this task's from here.
        // One its thread removed (as the project's rules asked) is gone: the task goes on in its folder.
        let inherited = before.filter(|_| matches!(standing, Standing::Join(_))).and_then(|before| {
            let handed = worktree::hand_on(&mut tasks[before].worktree);
            if handed.is_none() {
                plan.gone.extend(tasks[before].worktree.clone().filter(|w| w.left == Left::Gone));
            }
            handed
        });
        // The project the work it follows was in: a task that goes on doesn't carry one of its own.
        let folder = inherited.as_ref().map(|w| w.path.clone()).or_else(|| before.map(|b| tasks[b].folder(cfg)));
        let setup = before.map(|b| tasks[b].setup.clone());
        let left = before.and_then(|b| tasks[b].worktree.clone());
        let task = &mut tasks[at];
        task.status = Status::Working;
        task.started_at = Some(now_ms());
        if let Standing::Join(thread) = standing {
            task.began = began;
            task.thread = Some(thread.clone());
            task.worktree = inherited.or(task.worktree.take());
            keep_setup(task, setup.as_ref());
            // Its actor moves there at the turn's start (`Actor::leave_gone_folder`).
            if let Some(mut row) = hub.store.bot(&thread)?.map(|row| row.config) {
                let folder = folder.unwrap_or_else(|| task.folder(cfg));
                let leaves = left.is_some_and(|w| w.leaves(&row.cwd));
                super::thread::back_to_folder(hub, folder, &mut row, leaves)?;
            }
            plan.join.push((thread, task.clone()));
        } else {
            keep_remote(task, setup.as_ref());
            let mut thread = thread_bot(cfg, task);
            super::plan::prepare_thread(&hub.store, &mut thread, task);
            task.began = false;
            // One it has from before (it gave way, or is tried again) is where its work is.
            task.worktree.take_if(|w| !worktree::usable(w));
            // A bot's own folder keeps all its work in one place, with its versions (`agent::versions`); a routine's
            // run and another bot's request work where the bot said.
            let beside = task.source.own()
                && crate::agent::workspace::own_folder(&thread).is_none()
                && worktree::wanted(task.setup.place, cfg.worktree_mode, &thread.cwd, &others);
            task.place = if task.worktree.is_some() || beside { Place::Worktree } else { Place::Folder };
            task.thread = Some(thread.id.clone());
            {
                let _g = hub.emit_lock.locked();
                // As its bot is now: a change saved since `cfg` was read reaches only the threads saved by then
                // (`bot_changed`, which waits for the box's lock this pass holds).
                let now = hub.store.bot(&cfg.id)?.map_or_else(|| cfg.clone(), |row| row.config);
                super::follow(&hub.store, &now, std::slice::from_ref(task), &mut thread);
                hub.store.save_bot(&thread)?;
            }
            plan.start.push((thread, task.clone()));
        }
    }
    if let Some(over) = seated_past(seated, in_seats(hub, tasks, over), cfg.max_threads) {
        tasks::note_over_ceiling(hub, over, tasks::OverCeiling::Dispatch);
    }
    plan.settle = worktree::over(tasks, |thread| turn_runs(hub, thread, over) || sides_work(hub, thread, over));
    for thread in of(&hub.store, &cfg.id) {
        if tasks::of_thread(tasks, &thread.id).is_some()
            || turn_runs(hub, &thread.id, over)
            || followed_in(tasks, &thread.id)
        {
            continue;
        }
        if !tasks.iter().any(|i| i.thread.as_deref() == Some(&thread.id)) {
            plan.delete.push(thread.id);
        } else if hub.has_actor(&thread.id) {
            plan.end.push(thread.id);
        }
    }
    Ok(plan)
}

/// Task `id` of `tasks` works again in the thread it has. One whose thread went meanwhile starts over in another.
fn take_up_again(hub: &Hub, cfg: &BotConfig, tasks: &mut [Task], id: &str) -> Result<Option<(BotConfig, Task)>> {
    let front = tasks::front(tasks);
    let task = tasks::find(tasks, id)?;
    let Ok(mut thread) = super::thread::thread_of(&hub.store, task) else {
        tracing::warn!(task = id, "a thread that was to go on is gone: its work starts over in another");
        task.set_aside(front);
        task.cut_in = true;
        return Ok(None);
    };
    super::thread::reopen(hub, cfg, task, &mut thread)?;
    Ok(Some((thread, task.clone())))
}

/// How many past the ceiling `most` a pass put the bot's work, which took `before` seats and now `after`: none when it
/// seated nothing more (the box may be over it already, by design: a thread the user wrote to after it ended).
fn seated_past(before: usize, after: usize, most: Option<u8>) -> Option<usize> {
    if after > before { tasks::over_ceiling(after, most) } else { None }
}

/// Whether a waiting task of `tasks` goes on in `thread` once a seat is free: it follows the task that thread finished.
/// The thread stays meanwhile, so that task goes on in its session.
fn followed_in(tasks: &[Task], thread: &str) -> bool {
    let finished_there =
        |id: &str| tasks.iter().any(|i| i.id == id && i.status == Status::Done && i.thread.as_deref() == Some(thread));
    tasks.iter().any(|i| i.status == Status::Waiting && i.after.as_deref().is_some_and(finished_there))
}

/// Gives `thread` the words that take `bot`'s task `id` up again, in the session it kept, as [`begin`] gives a task: under
/// the box's lock, and only while the task is still on that thread.
fn go_on(hub: &Arc<Hub>, bot: &str, thread: &BotConfig, id: &str) {
    let given = {
        let _g = hub.work.boxes.locked();
        tasks::change_held(hub, bot, |tasks| {
            let Some(task) = tasks::of_thread_mut(tasks, &thread.id).filter(|task| task.id == id) else {
                return Ok(());
            };
            hub.work.answering(&thread.id, task.hops);
            super::thread::give(hub, task, thread)
        })
    };
    if let Err(error) = given {
        host_error!(hub, "couldn't hand work to a thread", error: &error, thread = %thread.id);
        finished(hub, thread, Outcome::not_dispatched(&error));
        return;
    }
    // An answer that came while it had no place. What can wait is in the prompt of the turn it has now.
    conclusion::wake(hub, &thread.id);
}

/// Hands `task` of `bot` to `thread` as its next turn. `first`: the thread is new, and starts here. A routine run's
/// prompt and another bot's request go as they are: they say themselves what the turn is and where its reply goes.
/// Under the box's lock, and only while the task is still on that thread: a Stop since the plan found no turn to stop.
/// The files a user's task starts with are copied before it.
fn begin(hub: &Arc<Hub>, bot: &str, thread: &BotConfig, task: &Task, first: bool) {
    // Copied before the lock, which every bot's box shares: a copy again is harmless.
    let files = if task.source == Source::User { handed(hub, bot, thread, &task.files) } else { Ok(Vec::new()) };
    let posted = {
        let _g = hub.work.boxes.locked();
        if tasks::of_thread(&tasks::load(&hub.store, bot), &thread.id).is_none_or(|on| on.id != task.id) {
            return;
        }
        if first {
            // As saved now: a change of its bot's since it was planned reached the row (`bot_changed`, which this
            // lock orders with), not `thread`, and so did a model switched since (`setThreadModel`, under this lock).
            let saved = hub.store.bot(&thread.id).ok().flatten().map_or_else(|| thread.clone(), |row| row.config);
            hub.spawn_bot(saved);
            sources::watch(hub, bot, &thread.id, task);
        }
        // The task's own chain, not the one a task before it left on this thread.
        hub.work.answering(&thread.id, task.hops);
        // Handed out by its bot: the two talk in a conversation of their own, which this task opens.
        if task.source == Source::Bot
            && let Err(error) = conversation::handed(hub, bot, &thread.id, &task.id)
                .and_then(|talk| show_handed_out(hub, bot, task, &talk.id))
        {
            tracing::warn!(task = task.id, error = format!("{error:#}"), "couldn't open a thread's conversation");
        }
        let message = match task.source {
            // The first is what the thread was told, shown folded as sent; a later one is quoted where it happened,
            // in words.
            Source::Bot if first => Ok(json!({"text": prompts::task_prompt(task, true), "from": "host"})),
            Source::Bot => Ok(json!({
                "text": format!("{}\n\n{}", task.title, task.brief),
                "from": "host",
                crate::chat::prompt::TOLD: prompts::task_prompt(task, false),
            })),
            // The user's own words, as the message that opens their thread (`thread`'s turn says who speaks), with
            // the files they started it with.
            // An outside app's words are marked as its own (`external`).
            Source::User => files.map(|files| {
                let mut message = json!({"text": task.brief, "attachments": files});
                // A plan opened from the chat shows the messages it opened with, folded, above its topic.
                if let Some(context) = task.context.as_ref().filter(|_| task.kind == Kind::Plan) {
                    message["planContext"] = context.clone().into();
                }
                if let Some(by) = &task.started_by {
                    by.mark(&mut message, &task.brief);
                }
                message
            }),
            // Its routine's prompt; what the chat passed on while it waited, its agent hears after it.
            Source::Routine { .. } => {
                let mut message = json!({"text": task.brief, "from": "host"});
                if let Some(told) = prompts::run_prompt(task) {
                    message[crate::chat::prompt::TOLD] = told.into();
                }
                Ok(message)
            }
        };
        message.and_then(|mut message| {
            super::outcome::from_bot(hub, thread, task, &mut message)?;
            super::thread::post(hub, thread, message)?;
            if let Some(by) = &task.started_by {
                super::outcome::opened_by_app(hub, thread, by, task);
            }
            // What was said before a thread of the user's own began follows its first message.
            if task.later.iter().any(|later| later.waits) {
                tasks::change_held(hub, bot, |tasks| super::thread::give(hub, tasks::find(tasks, &task.id)?, thread))?;
            }
            Ok(())
        })
    };
    if let Err(error) = posted {
        host_error!(hub, "couldn't hand work to a thread", error: &error, thread = %thread.id);
        finished(hub, thread, Outcome::not_dispatched(&error));
    }
}

/// The capsule in `bot`'s chat of `task`, which it handed out from there: it leads to `conversation`, also where an
/// earlier thread of the task had one, and follows the task from here on (`tasks::changed`). Under the box's lock.
fn show_handed_out(hub: &Hub, bot: &str, task: &Task, conversation: &str) -> Result<()> {
    if task.chat.group().is_some() {
        return Ok(());
    }
    hub.change_rounds(|c| {
        let to = serde_json::json!({"id": conversation, "name": task.title, "work": true});
        c.capsule(bot, &of_work(&task.id), conversation, c.max_turn(bot)?, &to)?;
        c.show_work(&task.id, &task.title, task.status.as_work())
    })
}

/// The files the user started a task of `bot`'s with, copied from the bot's uploads to `thread`'s, where the thread
/// reads them; their chat metadata.
/// ponytail: the bot's copies stay until its uploads are cleared, as a chat's do; delete them with the task if they
/// pile up.
fn handed(
    hub: &Arc<Hub>,
    bot: &str,
    thread: &BotConfig,
    files: &[serde_json::Value],
) -> Result<Vec<serde_json::Value>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).context("unknown bot")?.config;
    let (from, to) = (crate::chat::uploads::root(&owner), crate::chat::uploads::root(thread));
    for meta in files {
        crate::chat::uploads::copy(&from, &to, meta)?;
    }
    Ok(files.to_vec())
}

/// The checkouts (`worktree::top`) the threads of `tasks` other than `except` work in now, outside a worktree.
fn checkouts(hub: &Hub, tasks: &[Task], except: &str) -> Vec<std::path::PathBuf> {
    let threads = tasks.iter().filter(|i| i.id != except && i.status.live() && !i.in_worktree());
    let folders = threads.filter_map(|i| hub.store.bot(i.thread.as_deref()?).ok().flatten()).map(|row| row.config.cwd);
    folders.filter_map(|cwd| worktree::top(&cwd).map(std::path::Path::to_path_buf)).collect()
}

/// A thread bot for `cfg`: its config (on the threads' own agent, with Thread settings on) with what `task`'s `setup`
/// changes, without what stays with the chat: it works in `task.folder(cfg)` and has no projects.
fn thread_bot(cfg: &BotConfig, task: &Task) -> BotConfig {
    let base = BotConfig {
        cwd: task.folder(cfg),
        // Its folder is its own: the bot's projects are the bot's to send work to, with their shared folders.
        projects: Vec::new(),
        shared_folders: std::collections::BTreeMap::new(),
        ..task.setup.over(&fallback::threads(cfg))
    };
    as_side(cfg, base, format!("{THREAD_PREFIX}{}", uuid::Uuid::new_v4()), now_ms())
}

/// `base` as thread `id` of bot `cfg`: without what stays with the chat, whatever kind of thread it is (a task's
/// here, a group chat in `chat::group::chats`).
pub fn as_side(cfg: &BotConfig, base: BotConfig, id: String, created_at: i64) -> BotConfig {
    BotConfig {
        id,
        thread_of: Some(cfg.id.clone()),
        created_at,
        // Its alerts are its bot's (or its group's): the cards it raises in the chat, and the turn its report starts
        // there.
        notify: Some(false),
        lead: false,
        pinned: false,
        position: 0,
        section: None,
        auto_name: false,
        created_by: None,
        offered_to_network: false,
        reachable_by_assistants: false,
        // Computer use and Manage the team are its bot's (`work::bot_changed` keeps them so): the computer lock
        // (`screen::lock`) and the team lock (`manage::writes`) keep the chat and its threads from clashing.
        computer: cfg.computer,
        browser: cfg.browser,
        manage_team: cfg.manage_team,
        harness_mcp: cfg.harness_mcp,
        // As its bot's when it starts.
        shared_memory: Some(crate::chat::memory::shared(cfg)),
        // A thread runs no threads of its own.
        thread_agent: None,
        thread_fallbacks: Vec::new(),
        thread_mode: None,
        thread_fast_mode: None,
        thread_compaction: None,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    #[test]
    fn agent_mcp_follows_the_starter_even_with_another_base() {
        let owner = BotConfig { harness_mcp: false, ..bot("b", "Owner", "/nowhere") };
        let base = bot("c", "Other", "/nowhere");
        assert!(base.harness_mcp);
        assert!(!as_side(&owner, base, "side".into(), 0).harness_mcp);
    }

    fn task(id: &str, status: Status, order: i64) -> Task {
        serde_json::from_value(json!({
            "id": id, "title": id, "brief": "x", "status": status, "order": order, "createdAt": 0,
        }))
        .expect("a task")
    }

    fn after(id: &str, order: i64, before: &str) -> Task {
        Task { after: Some(before.into()), ..task(id, Status::Waiting, order) }
    }

    fn on(thread: &str, task: Task) -> Task {
        Task { thread: Some(thread.into()), ..task }
    }

    fn capacity(free: usize, running: usize) -> Capacity {
        Capacity { free, running, near_limit: false, chat_free: true }
    }

    fn stand(tasks: &[Task], capacity: Capacity, thread: ThreadState) -> Vec<(String, Standing)> {
        standings(tasks, &capacity, |_| thread, |_| false)
    }

    fn of(standings: &[(String, Standing)]) -> Vec<(&str, &Standing)> {
        standings.iter().map(|(id, s)| (id.as_str(), s)).collect()
    }

    #[test]
    fn a_thread_gets_its_bots_computer_use_and_manage_the_team() {
        let on = BotConfig { computer: true, manage_team: true, ..bot("b", "Bot", "/nowhere") };
        let thread = thread_bot(&on, &task("a", Status::Waiting, 0));
        assert_eq!((thread.computer, thread.manage_team), (true, true));
        let thread = thread_bot(&bot("b", "Bot", "/nowhere"), &task("a", Status::Waiting, 0));
        assert_eq!((thread.computer, thread.manage_team), (false, false));
    }

    #[test]
    fn waiting_tasks_start_in_order_up_to_the_free_places_and_the_rest_say_how_far_back_they_are() {
        let tasks = [
            task("c", Status::Waiting, 3),
            task("a", Status::Waiting, -1),
            on("t1", task("w", Status::Working, 0)),
            task("b", Status::Waiting, 2),
            task("d", Status::Waiting, 4),
            task("old", Status::Done, 1),
        ];
        let standings = stand(&tasks, capacity(1, 1), ThreadState::Gone);
        assert_eq!(
            of(&standings),
            [
                ("a", &Standing::Start),
                ("b", &Standing::Wait(Wait::Next)),
                ("c", &Standing::Wait(Wait::Behind { ahead: 1 })),
                ("d", &Standing::Wait(Wait::Behind { ahead: 2 })),
            ]
        );
        let none = stand(&tasks, capacity(0, 1), ThreadState::Gone);
        assert_eq!(none[0], ("a".into(), Standing::Wait(Wait::Next)), "nothing is refused for being over the ceiling");
    }

    #[test]
    fn a_task_that_would_go_on_in_its_thread_waits_for_a_seat_first_in_line() {
        // Every seat is taken: the thread of `a` is idle, and going on there would make one more than the ceiling.
        let tasks = [on("t1", task("a", Status::Done, 0)), task("b", Status::Waiting, 1), after("c", 2, "a")];
        let standings = stand(&tasks, capacity(0, 2), ThreadState::Idle);
        assert_eq!(
            of(&standings),
            [("b", &Standing::Wait(Wait::Behind { ahead: 1 })), ("c", &Standing::Wait(Wait::Next))],
            "it takes the next seat, ahead of the ordinary task"
        );
        // A follow-up of a thread the user started takes no seat, so it goes on at once.
        let user = Task { source: Source::User, ..after("c", 2, "a") };
        let tasks = [on("t1", Task { source: Source::User, ..task("a", Status::Done, 0) }), user];
        assert_eq!(stand(&tasks, capacity(0, 2), ThreadState::Idle)[0].1, Standing::Join("t1".into()));
    }

    #[test]
    fn only_a_pass_that_seats_work_past_the_ceiling_counts_as_one() {
        assert_eq!(seated_past(1, 2, Some(1)), Some(1), "it started work past the ceiling");
        assert_eq!(seated_past(0, 1, Some(1)), None, "at the ceiling");
        assert_eq!(seated_past(2, 2, Some(1)), None, "over it already (a reopened thread), it seated nothing more");
        assert_eq!(seated_past(3, 2, Some(1)), None, "work left");
        assert_eq!(seated_past(1, 9, None), None, "no ceiling to pass");
    }

    #[test]
    fn a_thread_with_a_follow_up_waiting_for_a_seat_stays() {
        let tasks = [on("t1", task("a", Status::Done, 0)), after("c", 2, "a"), on("t2", task("d", Status::Done, 1))];
        assert!(followed_in(&tasks, "t1"), "c goes on there once a seat is free");
        assert!(!followed_in(&tasks, "t2"), "nothing follows d: its thread ends");
        let stopped = [on("t1", task("a", Status::Stopped, 0)), after("c", 2, "a")];
        assert!(!followed_in(&stopped, "t1"), "c is an ordinary task: it starts in a thread of its own");
    }

    #[test]
    fn a_users_thread_starts_past_the_ceiling_and_the_bots_own_turn_but_not_near_the_usage_limit() {
        let user = |id: &str, order: i64| Task { source: Source::User, ..task(id, Status::Waiting, order) };
        let tasks = [task("a", Status::Waiting, 1), user("u", 2), task("b", Status::Waiting, 3)];
        let full = Capacity { chat_free: false, ..capacity(0, 1) };
        let standings = stand(&tasks, full, ThreadState::Gone);
        let expected = [
            ("a", &Standing::Wait(Wait::Next)),
            ("u", &Standing::Start),
            ("b", &Standing::Wait(Wait::Behind { ahead: 1 })),
        ];
        assert_eq!(of(&standings), expected, "it takes no place in the bot's queue");
        let near = Capacity { near_limit: true, ..capacity(0, 1) };
        assert_eq!(stand(&tasks, near, ThreadState::Gone)[1].1, Standing::Wait(Wait::Usage));
    }

    #[test]
    fn a_new_thread_waits_for_the_bots_own_turn_to_end() {
        let tasks = [task("a", Status::Waiting, 1)];
        let busy = Capacity { chat_free: false, ..capacity(3, 0) };
        assert_eq!(stand(&tasks, busy, ThreadState::Gone)[0].1, Standing::Wait(Wait::Next));
    }

    #[test]
    fn near_the_usage_limit_one_thread_runs_at_a_time() {
        let tasks = [task("a", Status::Waiting, 1), task("b", Status::Waiting, 2)];
        let near = Capacity { near_limit: true, ..capacity(3, 0) };
        let standings = stand(&tasks, near, ThreadState::Gone);
        assert_eq!(of(&standings), [("a", &Standing::Start), ("b", &Standing::Wait(Wait::Usage))]);
        // A seat is free, but a thread runs.
        let asking = Capacity { near_limit: true, ..capacity(1, 1) };
        assert_eq!(stand(&tasks, asking, ThreadState::Gone)[0].1, Standing::Wait(Wait::Usage));
        // No ceiling (`maxThreads` null): every task starts, but near the limit still one at a time.
        let three = [task("a", Status::Waiting, 1), task("b", Status::Waiting, 2), task("c", Status::Waiting, 3)];
        let unlimited = capacity(usize::MAX, 0);
        assert!(stand(&three, unlimited, ThreadState::Gone).iter().all(|(_, s)| *s == Standing::Start));
        let near = Capacity { near_limit: true, ..unlimited };
        let standings = stand(&three, near, ThreadState::Gone);
        assert_eq!(standings.iter().filter(|(_, s)| *s == Standing::Start).count(), 1, "one at a time");
        // Every seat taken: they wait for a seat, which the guard has nothing to do with.
        let full = Capacity { near_limit: true, ..capacity(0, 1) };
        let standings = stand(&tasks, full, ThreadState::Gone);
        assert_eq!(
            of(&standings),
            [("a", &Standing::Wait(Wait::Next)), ("b", &Standing::Wait(Wait::Behind { ahead: 1 }))]
        );
    }

    #[test]
    fn a_task_the_user_starts_anyway_runs_beside_another_near_the_usage_limit() {
        let anyway = Task { past_limit: true, ..task("b", Status::Waiting, 2) };
        let tasks = [task("a", Status::Waiting, 1), anyway, task("c", Status::Waiting, 3)];
        let near = Capacity { near_limit: true, ..capacity(3, 1) };
        let standings = stand(&tasks, near, ThreadState::Gone);
        let waits = Standing::Wait(Wait::Usage);
        assert_eq!(of(&standings), [("a", &waits), ("b", &Standing::Start), ("c", &waits)]);
    }

    #[test]
    fn a_bot_that_doesnt_slow_down_near_the_usage_limit_runs_up_to_its_ceiling() {
        let hub = hub();
        let resets = now_ms() / 1000 + 3600;
        let five_hour = json!({"used_percentage": 91, "resets_at": resets});
        crate::usage::ingest_statusline(&hub, None, &json!({"rate_limits": {"five_hour": five_hour}}));
        let full_speed = BotConfig { backend: "claude".into(), ..bot("b", "Bot", "/nowhere") };
        assert!(!super::capacity(&hub, &full_speed, &[], None).near_limit, "off unless turned on");
        let slows = BotConfig { slow_near_limit: true, ..full_speed };
        assert!(super::capacity(&hub, &slows, &[], None).near_limit);
        let later = BotConfig { slow_near_limit_percent: 95, ..slows };
        assert!(!super::capacity(&hub, &later, &[], None).near_limit, "the user's percent, not 75");
    }

    #[test]
    fn a_task_follows_another_into_its_thread_once_that_thread_is_idle() {
        let working = [on("t1", task("a", Status::Working, 0)), after("b", 1, "a")];
        assert_eq!(stand(&working, capacity(2, 1), ThreadState::Busy)[0].1, Standing::Wait(Wait::After));

        let done = [on("t1", task("a", Status::Done, 0)), after("b", 1, "a"), after("c", 2, "a")];
        let standings = stand(&done, capacity(3, 0), ThreadState::Idle);
        assert_eq!(
            of(&standings),
            [("b", &Standing::Join("t1".into())), ("c", &Standing::Wait(Wait::After))],
            "one task at a time in a session"
        );
        assert_eq!(stand(&done, capacity(3, 0), ThreadState::Busy)[0].1, Standing::Wait(Wait::After));

        // The thread that would take it is gone, or what it followed failed or was stopped: an ordinary task.
        assert_eq!(stand(&done, capacity(3, 0), ThreadState::Gone)[0].1, Standing::Start);
        let stopped = [on("t1", task("a", Status::Stopped, 0)), after("b", 1, "a")];
        assert_eq!(stand(&stopped, capacity(3, 0), ThreadState::Idle)[0].1, Standing::Start);
        let dropped = [after("b", 1, "a")];
        assert_eq!(stand(&dropped, capacity(3, 0), ThreadState::Idle)[0].1, Standing::Start);
        // What it follows hasn't started yet.
        let waiting = [task("a", Status::Waiting, 5), after("b", 1, "a")];
        let standings = stand(&waiting, capacity(1, 0), ThreadState::Gone);
        assert_eq!(of(&standings), [("b", &Standing::Wait(Wait::After)), ("a", &Standing::Start)]);
    }

    #[test]
    fn a_task_that_cant_start_yet_leaves_its_place_to_the_ones_behind_it() {
        // A routine's next runs wait for the one under way: the bot's ordinary task behind them starts.
        let tasks = [task("r1", Status::Waiting, 0), task("r2", Status::Waiting, 1), task("b", Status::Waiting, 2)];
        let standings = standings(&tasks, &capacity(1, 1), |_| ThreadState::Gone, |i| i.id.starts_with('r'));
        assert_eq!(
            of(&standings),
            [("r1", &Standing::Wait(Wait::Next)), ("r2", &Standing::Wait(Wait::Next)), ("b", &Standing::Start)]
        );
    }

    #[test]
    fn an_idle_thread_keeps_its_place_for_the_task_that_follows() {
        // One thread at once: the thread of `a` is idle and `c` follows `a`, so the ordinary `b` ahead of it still waits.
        let tasks = [on("t1", task("a", Status::Done, 0)), task("b", Status::Waiting, 1), after("c", 2, "a")];
        let standings = stand(&tasks, capacity(1, 0), ThreadState::Idle);
        assert_eq!(of(&standings), [("b", &Standing::Wait(Wait::Next)), ("c", &Standing::Join("t1".into()))]);
    }

    #[test]
    fn work_stopped_before_its_thread_started_never_reaches_it() {
        let hub = hub();
        let cfg = bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let planned = tasks::load(&hub.store, "b1").remove(0);
        // A Stop between the plan and the start: no actor yet to tell.
        tasks::change(&hub, "b1", |tasks| {
            tasks[0].status = Status::Stopped;
            Ok(())
        })
        .expect("stopped");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg };
        begin(&hub, "b1", &thread, &planned, true);
        assert!(!hub.has_actor("thread-1"), "it never starts");
    }

    /// A thread goes on with the task that follows its last one: its rounds are that task's, not what the last left.
    #[tokio::test]
    async fn a_following_task_brings_its_own_rounds_to_the_thread() {
        let hub = hub();
        let cfg = bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg };
        hub.store.save_bot(&thread).expect("saved");
        tasks::change(&hub, "b1", |tasks| {
            tasks[0].hops = 6;
            Ok(())
        })
        .expect("saved");
        hub.work.answering("thread-1", 0);
        begin(&hub, "b1", &thread, &tasks::load(&hub.store, "b1").remove(0), false);
        assert_eq!(hub.work.hops("thread-1"), 6);
    }

    #[test]
    fn work_tried_again_waits_while_its_worktree_is_looked_over() {
        let hub = hub();
        hub.store.save_bot(&BotConfig { max_threads: Some(2), ..bot("b1", "Mika", "/nowhere") }).expect("saved");
        let worktree = json!({"branch": "codync/t", "path": "/w", "cwd": "/w", "base": "abc", "left": "settling"});
        let waiting = json!({"id": "i1", "title": "Work", "brief": "x", "status": "waiting", "order": 1,
            "createdAt": 0, "worktree": worktree});
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([waiting]).to_string()).expect("saved");
        run(&hub, "b1", None);
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Waiting);
    }

    #[test]
    fn a_routines_next_run_gives_its_place_to_the_task_behind_it() {
        let hub = hub();
        let cfg = BotConfig { max_threads: Some(2), ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let routine = json!({"name": "Check", "instruction": "x", "triggers": [{"type": "interval", "seconds": 1800}]});
        let routine =
            hub.routines.save(&hub, "b1", &routine).expect("saved")["routine"]["id"].as_str().map(str::to_owned);
        let routine = routine.expect("its id");
        let run = |n: usize| {
            let run = hub.routines.enqueue(&hub.store, "b1", &routine, json!({}), Some(format!("d{n}")), false);
            let run = run.expect("queued")["run"]["id"].as_str().map(str::to_owned).expect("its id");
            let source = Source::Routine { id: routine.clone(), run };
            Task { source, order: i64::try_from(n).expect("small"), ..Task::waiting("Check", "", None, None, 0) }
        };
        let ordinary = Task { order: 2, ..Task::waiting("Dig", "x", None, None, 0) };
        let box_ = [run(0), run(1), ordinary];
        let ids: Vec<String> = box_.iter().map(|i| i.id.clone()).collect();
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &serde_json::to_string(&box_).expect("json")).expect("saved");
        let pass = || tasks::change(&hub, "b1", |tasks| plan(&hub, &cfg, tasks, None)).expect("planned");
        let started = |p: &Plan| p.start.iter().map(|(_, task)| task.id.clone()).collect::<Vec<_>>();

        let first = pass();
        assert_eq!((started(&first), first.again), (vec![ids[0].clone()], true), "the second run waits for the first");
        let shown = tasks::shown(&hub, &cfg);
        let wait = shown.iter().find(|i| i.task.id == ids[1]).and_then(|i| i.wait);
        assert_eq!(wait, Some(Wait::Next));
        assert_eq!(started(&pass()), [ids[2].clone()], "the task behind it takes the free thread");
    }

    #[test]
    fn a_new_thread_is_approved_as_its_bot_is_as_it_is_saved() {
        let hub = hub();
        // Thread settings: the threads run on Codex, a thread the user starts on Claude runs on the bot's own agent.
        let codex: crate::store::Fallback = serde_json::from_value(json!({"backend": "codex"})).expect("a step");
        let read = BotConfig { max_threads: Some(2), thread_agent: Some(codex), ..bot("b1", "Mika", "/nowhere") };
        // Saved after the dispatcher read the bot: Bypass permissions reaches the threads it starts.
        let now = BotConfig { mode: Some("bypassPermissions".into()), ..read.clone() };
        hub.store.save_bot(&now).expect("saved");
        let on_claude = Setup { backend: Some("claude".into()), ..Setup::default() };
        let box_ = [
            Task::waiting("Dig", "x", None, None, 0),
            Task { setup: on_claude, ..Task::waiting("Fix", "x", None, None, 0) },
        ];
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &serde_json::to_string(&box_).expect("json")).expect("saved");
        let planned = tasks::change(&hub, "b1", |tasks| plan(&hub, &read, tasks, None)).expect("planned");
        let modes: Vec<_> =
            planned.start.iter().map(|(thread, _)| (thread.backend.as_str(), thread.mode.as_deref())).collect();
        assert_eq!(modes, [("codex", Some("bypassPermissions")), ("claude", Some("bypassPermissions"))]);
        let saved = |thread: &BotConfig| hub.store.bot(&thread.id).expect("read").expect("saved").config.mode;
        assert!(planned.start.iter().all(|(thread, _)| saved(thread) == thread.mode), "saved as it starts");
    }

    #[test]
    fn a_thread_still_stopping_keeps_its_place() {
        let hub = hub();
        let cfg = BotConfig { max_threads: Some(1), ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime("thread-1", |rt| rt.status = BotStatus::Working);
        let replaced = [on("thread-1", task("a", Status::Stopped, 0)), task("b", Status::Waiting, 1)];
        let p = super::capacity(&hub, &cfg, &replaced, None);
        assert_eq!((p.free, p.running), (0, 1), "the replacement waits for it");
        assert_eq!(super::capacity(&hub, &cfg, &replaced, Some("thread-1")).free, 1, "its turn is over");
    }

    /// The turns of the chat and of a thread it stopped end at once: each looks while the other still reads as
    /// working. The second to look starts what waits, or nobody does until the hourly look.
    #[test]
    fn of_two_turns_that_end_at_once_the_second_finds_the_chat_and_the_seat_free() {
        for (first, second) in [("b1", "thread-1"), ("thread-1", "b1")] {
            let hub = hub();
            let cfg = BotConfig { max_threads: Some(1), ..bot("b1", "Mika", "/nowhere") };
            hub.store.save_bot(&cfg).expect("saved");
            let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
            hub.store.save_bot(&thread).expect("saved");
            let works = |id: &str, since: i64| {
                hub.set_runtime(id, |rt| {
                    rt.status = BotStatus::Working;
                    rt.started_at = Some(since);
                });
            };
            works("b1", 1);
            works("thread-1", 2);
            let box_ = [on("thread-1", task("a", Status::Stopped, 0)), task("b", Status::Waiting, 1)];
            let json = serde_json::to_string(&box_).expect("json");
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json).expect("saved");

            hub.mark_turn_ended(first);
            run(&hub, "b1", Some(first));
            assert_eq!(tasks::load(&hub.store, "b1")[1].status, Status::Waiting, "{second} still runs");
            let p = super::capacity(&hub, &cfg, &box_, Some(second));
            assert_eq!((p.free, p.chat_free), (1, true), "{first} ended before {second}");
            // Its next turn runs like any other.
            works(first, 3);
            let p = super::capacity(&hub, &cfg, &box_, Some(second));
            assert!(p.free == 0 || !p.chat_free, "{first} works again");
        }
    }

    #[test]
    fn a_thread_waiting_on_the_user_keeps_its_seat_so_its_answer_never_passes_the_ceiling() {
        // As on 2026-11-29: five seats, five threads working, one of them on an approval card. The next task waited.
        let hub = hub();
        let cfg = BotConfig { max_threads: Some(5), ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let mut box_: Vec<Task> =
            (0..5).map(|n| on(&format!("thread-{n}"), task(&format!("w{n}"), Status::Working, n))).collect();
        box_.push(task("next", Status::Waiting, 9));
        hub.set_runtime("thread-2", |rt| rt.status = BotStatus::NeedsYou);
        let p = super::capacity(&hub, &cfg, &box_, None);
        assert_eq!((p.free, p.running), (0, 5), "every seat is taken, the asking thread's too");
        assert_eq!(stand(&box_, p, ThreadState::Gone), [("next".to_owned(), Standing::Wait(Wait::Next))]);
        // A thread the user started takes no seat, asking or not.
        box_[4].source = Source::User;
        assert_eq!(super::capacity(&hub, &cfg, &box_, None).free, 1);
        // A lower ceiling than what works starts nothing.
        let lowered = BotConfig { max_threads: Some(3), ..cfg };
        assert_eq!(super::capacity(&hub, &lowered, &box_, None).free, 0);
        // No ceiling: always room.
        let unlimited = BotConfig { max_threads: None, ..lowered };
        assert_eq!(super::capacity(&hub, &unlimited, &box_, None).free, usize::MAX);
    }

    #[test]
    fn work_that_goes_on_in_a_thread_keeps_the_project_and_approvals_of_the_work_before_it() {
        let cfg = bot("b1", "Mika", "/nowhere");
        let plan = tasks::Approval { mode: Some("plan".into()) };
        let first = Task {
            setup: Setup {
                cwd: Some("/projects/api".into()),
                backend: Some("codex".into()),
                approval: Some(plan.clone()),
                fast_mode: Some(true),
                compaction: Some(codync_mem::compaction::Threshold::Early),
                ..Setup::default()
            },
            ..task("a", Status::Done, 0)
        };
        let mut second = task("b", Status::Waiting, 1);
        keep_setup(&mut second, Some(&first.setup));
        let mut third = task("c", Status::Waiting, 2);
        keep_setup(&mut third, Some(&second.setup));
        assert_eq!(third.folder(&cfg), "/projects/api", "down a chain of work that follows");
        // The thread keeps the approvals the user started it with once the first task leaves the box, with the agent
        // they are for, should the task be tried again in a thread of its own.
        assert_eq!((third.setup.approval, third.setup.backend.as_deref()), (Some(plan), Some("codex")));
        // And the Fast mode and compaction picked in its model panel (`setThreadOptions`), as `tasks::own_of` reads them.
        assert_eq!(
            (third.setup.fast_mode, third.setup.compaction),
            (Some(true), Some(codync_mem::compaction::Threshold::Early))
        );
        let mut own = Task {
            setup: Setup { cwd: Some("/projects/web".into()), ..Setup::default() },
            ..task("d", Status::Waiting, 3)
        };
        keep_setup(&mut own, Some(&first.setup));
        assert_eq!(own.folder(&cfg), "/projects/web", "one it was given stays");
        let remote: crate::remote_work::folder::RemoteFolder =
            serde_json::from_value(json!({"computer": "vps", "path": "/srv/app", "worktree": true})).expect("a folder");
        let there =
            Task { setup: Setup { remote: Some(remote.clone()), ..Setup::default() }, ..task("e", Status::Done, 4) };
        let mut next = task("f", Status::Waiting, 5);
        keep_setup(&mut next, Some(&there.setup));
        assert_eq!(next.setup.remote.as_ref(), Some(&remote), "work that follows goes on on the other computer");
        let mut apart = task("g", Status::Waiting, 6);
        keep_remote(&mut apart, Some(&there.setup));
        assert_eq!(apart.setup.remote.as_ref(), Some(&remote), "in a thread of its own too");
        keep_setup(&mut own, Some(&there.setup));
        assert_eq!(own.setup.remote, None, "one given a folder here stays here");
    }

    #[test]
    fn why_a_task_waits_reads_as_the_wire_says() {
        assert_eq!(json!(Wait::Next), json!({"kind": "next"}));
        assert_eq!(json!(Wait::Behind { ahead: 2 }), json!({"kind": "behind", "ahead": 2}));
        assert_eq!(json!(Wait::After), json!({"kind": "after"}));
        assert_eq!(json!(Wait::Usage), json!({"kind": "usage"}));
    }
}
