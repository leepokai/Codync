//! What the user (the API) and the bot (`steer_task`) do to when a task runs: move it first, start it now, stop it, drop
//! it, try it again. What it is to do changes in `update`.

use super::dispatch::{Capacity, Standing, Wait};
use super::tasks::{self, Kind, Party, Status, Task, find};
use super::{dispatch, ended, sources, task_over};
use crate::hub::Hub;
use crate::store::{BotConfig, now_ms};
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// What is done to a task: `work_steered`'s `how`.
#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Steer {
    First,
    Start,
    Stop,
    /// The user's alone, as is `Retry`.
    Drop,
    Retry,
    /// The user's alone: Start anyway, past the usage guard, never making work give way.
    Anyway,
}

impl Steer {
    /// The steer an API method asks for.
    pub fn of_method(method: &str) -> Option<Self> {
        Some(match method {
            "workFirst" => Self::First,
            "workCutIn" => Self::Start,
            "stopWork" => Self::Stop,
            "dropWork" => Self::Drop,
            "retryWork" => Self::Retry,
            "workStartAnyway" => Self::Anyway,
            _ => return None,
        })
    }
}

/// The settings of live bot `bot`.
pub(super) fn config(hub: &Hub, bot: &str) -> Result<BotConfig> {
    Ok(hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config)
}

fn waiting<'a>(tasks: &'a mut [Task], id: &str) -> Result<&'a mut Task> {
    let task = find(tasks, id)?;
    if task.status != Status::Waiting {
        bail!("\"{}\" isn't waiting", task.title);
    }
    Ok(task)
}

/// Closes the work of the threads that gave their task up, then looks over the box.
fn settle(hub: &Arc<Hub>, bot: &str, released: Option<String>) {
    if let Some(thread) = released {
        super::thread::answers_left(hub, &thread);
        // Its turn's end clears it away; with no turn running, the dispatcher does at once.
        let _ = hub.stop_bot(&thread);
    }
    dispatch(hub, bot);
}

/// A waiting task moves to the front. Order only.
pub fn first(hub: &Arc<Hub>, bot: &str, id: &str) -> Result<()> {
    tasks::change(hub, bot, |tasks| {
        let front = tasks::front(tasks);
        waiting(tasks, id)?.order = front;
        Ok(())
    })?;
    settle(hub, bot, None);
    Ok(())
}

/// `task` gives its thread up to start again later. What the user wrote to its thread and no turn took yet goes with
/// it, as what they said since (the closed thread's Stop takes those messages back). The thread, to close.
fn release(hub: &Hub, task: &mut Task, front: i64) -> Option<String> {
    let thread = task.thread.clone();
    if let Some(thread) = &thread {
        super::thread::carry(&hub.store, task, thread);
        task_over(hub, thread, None);
    }
    task.set_aside(front);
    thread
}

/// Sets `gives_way` aside, if any, and puts `id` first. The thread that gave its task up, to close.
fn give_way(hub: &Hub, tasks: &mut [Task], id: &str, gives_way: Option<&str>) -> Result<Option<String>> {
    let mut released = None;
    if let Some(gives_way) = gives_way {
        let front = tasks::front(tasks);
        let task = find(tasks, gives_way)?;
        released = release(hub, task, front);
        task.cut_in = true;
    }
    let front = tasks::front(tasks);
    find(tasks, id)?.order = front;
    Ok(released)
}

/// The working task that gives way to one cutting in: `instead_of`, else the one that started last. Only the bot's
/// own work in one of its seats gives way: it starts again later, which a routine run or a request never does, and a
/// thread the user started, or one that only waits for an answer, frees no seat. Never `followed`, the work the task was to go on after: it cuts in to run
/// beside it.
fn giver(hub: &Hub, tasks: &mut [Task], instead_of: Option<&str>, followed: Option<&str>) -> Result<Option<String>> {
    let Some(named) = instead_of else {
        let working =
            dispatch::at_work(hub, tasks, None).filter(|i| i.source.is_bot() && Some(i.id.as_str()) != followed);
        return Ok(working.max_by_key(|i| i.started_at).map(|i| i.id.clone()));
    };
    let task = find(tasks, named)?;
    if task.status != Status::Working {
        bail!("\"{}\" isn't working: nothing to give way", task.title);
    }
    if task.thread.as_deref().is_some_and(|thread| dispatch::only_waits(hub, thread, None)) {
        bail!("\"{}\" only waits for an answer: it takes no seat meanwhile, so it can't give way", task.title);
    }
    if task.source.is_user() {
        bail!("\"{}\" is a thread the user started: it takes no seat, so it can't give way", task.title);
    }
    if !task.source.own() {
        bail!("\"{}\" is a routine run or another bot's request: it can't give way, stop it instead", task.title);
    }
    if followed == Some(named) {
        bail!("\"{}\" is the work it follows: it starts beside it, so name another to give way", task.title);
    }
    Ok(Some(named.to_owned()))
}

/// A waiting task starts now. One that follows unfinished work (`after`) stops following it once it starts: it works
/// in a thread of its own, in the project that work was given, and that work never gives way to it. With every thread
/// busy a working task gives way (`instead_of`, else the one that started last): its thread is closed, and it waits at
/// the front to start again in a new session. With a thread free, or when the task couldn't start anyway (no work can
/// give way, it waits for usage), this is [`first`], and it still follows what it followed.
pub fn cut_in(hub: &Arc<Hub>, bot: &str, id: &str, instead_of: Option<&str>) -> Result<()> {
    let cfg = config(hub, bot)?;
    let released = tasks::change(hub, bot, |tasks| cut_in_box(hub, &cfg, tasks, id, instead_of))?;
    settle(hub, bot, released);
    Ok(())
}

/// [`cut_in`] in `cfg`'s box `tasks`: the thread that gave its task up, to close.
fn cut_in_box(
    hub: &Hub,
    cfg: &BotConfig,
    tasks: &mut [Task],
    id: &str,
    instead_of: Option<&str>,
) -> Result<Option<String>> {
    waiting(tasks, id)?;
    let before = standing(hub, cfg, tasks, id, None);
    let follows = before == Some(Standing::Wait(Wait::After));
    let followed = find(tasks, id)?.after.clone().filter(|_| follows);
    let full = dispatch::capacity(hub, cfg, tasks, None).free == 0;
    let gives_way = giver(hub, tasks, instead_of, followed.as_deref())?.filter(|_| full);
    // Tried on a copy first: a session is only closed, and what it follows let go, for a task that then starts.
    let mut freed = tasks.to_vec();
    if follows {
        stop_following(&mut freed, id)?;
    }
    let closed = give_way(hub, &mut freed, id, gives_way.as_deref())?;
    // The bot's own turn (it may be the one steering) only delays the start, and so does the closed thread's
    // while it stops.
    // A follow-up whose thread is idle goes on there once a seat is free.
    let starts = matches!(
        standing(hub, cfg, &freed, id, closed.as_deref()),
        Some(Standing::Start | Standing::Join(_) | Standing::Again)
    );
    if starts && follows {
        stop_following(tasks, id)?;
    }
    give_way(hub, tasks, id, gives_way.as_deref().filter(|_| starts))
}

/// Start anyway (`workStartAnyway`, the user's alone): waiting task `id` goes past the usage guard (`pastLimit`) and to
/// the front. It starts beside what runs, in a free seat or as a thread the user started (which takes none); nothing
/// ever gives way to it. Once every seat is taken (another app started one first), it waits first in line for a seat.
pub fn start_anyway(hub: &Arc<Hub>, bot: &str, id: &str) -> Result<()> {
    let cfg = config(hub, bot)?;
    tasks::change(hub, bot, |tasks| start_anyway_box(hub, &cfg, tasks, id))?;
    settle(hub, bot, None);
    Ok(())
}

/// [`start_anyway`] in `cfg`'s box `tasks`.
fn start_anyway_box(hub: &Hub, cfg: &BotConfig, tasks: &mut [Task], id: &str) -> Result<()> {
    waiting(tasks, id)?;
    if standing(hub, cfg, tasks, id, None) == Some(Standing::Wait(Wait::Usage)) {
        dispatch::usage_guard(hub, cfg, dispatch::GuardAction::StartedAnyway);
    }
    let front = tasks::front(tasks);
    let task = waiting(tasks, id)?;
    task.past_limit = true;
    task.order = front;
    Ok(())
}

/// Where waiting task `id` of `tasks` stands once the bot's own turn is over (`closed`: a thread that gave it way, still
/// stopping).
fn standing(hub: &Hub, cfg: &BotConfig, tasks: &[Task], id: &str, closed: Option<&str>) -> Option<Standing> {
    let capacity = Capacity { chat_free: true, ..dispatch::capacity(hub, cfg, tasks, closed) };
    let standings = dispatch::standings(
        tasks,
        &capacity,
        |thread| dispatch::thread_state(hub, thread, None),
        |task| dispatch::held(hub, task),
    );
    standings.into_iter().find(|(task, _)| task == id).map(|(_, standing)| standing)
}

/// Waiting task `id` no longer follows the task it was to go on after: it works in that task's project, not its thread.
fn stop_following(tasks: &mut [Task], id: &str) -> Result<()> {
    let before = find(tasks, id)?.after.take();
    let project = before.and_then(|before| project_of(tasks, &before));
    let task = find(tasks, id)?;
    if task.setup.cwd.is_none() {
        task.setup.cwd = project;
    }
    Ok(())
}

/// The project task `id` works in when it names none: the one of the work it follows, down the chain
/// (`dispatch::keep_setup` passes it on only as each one joins its thread). The chain ends at a task that started (its
/// project was settled then) and at one that failed or was stopped (what follows it starts on its own). None: the
/// bot's default.
fn project_of(tasks: &[Task], id: &str) -> Option<String> {
    let mut at = tasks.iter().find(|i| i.id == id);
    // A chain is as long as the box at most: a loop in it stops there.
    for _ in 0..tasks.len() {
        let task = at?;
        if let Some(cwd) = &task.setup.cwd {
            return Some(cwd.clone());
        }
        if task.status != Status::Waiting {
            return None;
        }
        at = task
            .after
            .as_deref()
            .and_then(|before| tasks.iter().find(|i| i.id == before))
            .filter(|before| !matches!(before.status, Status::Failed | Status::Stopped));
    }
    None
}

/// Why `bot`'s task `id` still waits after `steer_task start`, in words for the bot; none once it works.
pub(super) fn still_waits(hub: &Hub, bot: &str, id: &str) -> Option<String> {
    let cfg = config(hub, bot).ok()?;
    let mut tasks = tasks::load(&hub.store, bot);
    let task = tasks.iter().find(|i| i.id == id && i.status == Status::Waiting)?;
    if dispatch::held(hub, task) {
        return Some(HELD.into());
    }
    let note = match standing(hub, &cfg, &tasks, id, None)? {
        Standing::Start | Standing::Join(_) | Standing::Again => AFTER_TURN,
        Standing::Wait(Wait::Usage) => {
            return Some(format!(
                "It would start now, but the agent is near its usage limit: {}",
                dispatch::usage_guard_note(&cfg)
            ));
        }
        Standing::Wait(Wait::After) => FOLLOWS,
        // Dispatch never stands a task on a limit's reset: only its thread's turn waits for one (`tasks::shown`).
        Standing::Wait(Wait::LimitReset { .. }) => LIMIT_RESET,
        // A thread that gave way, or was told to stop, still ends its turn.
        Standing::Wait(Wait::Next | Wait::Behind { .. })
            if dispatch::capacity(hub, &cfg, &tasks, None).running > dispatch::at_work(hub, &tasks, None).count() =>
        {
            STOPPING
        }
        // Its own work could give way, yet one seat freed would leave none: more works than the ceiling.
        Standing::Wait(Wait::Next | Wait::Behind { .. }) if giver(hub, &mut tasks, None, None).ok()?.is_some() => OVER,
        Standing::Wait(Wait::Next | Wait::Behind { .. }) => NO_GIVER,
    };
    Some(note.into())
}

const LIMIT_RESET: &str = "Every agent its thread runs on is out of usage: it goes out again by itself when the first \
                           limit resets.";
const AFTER_TURN: &str = "It is first in line and starts as soon as this turn of yours ends: work never starts during \
                          your own turn.";
const FOLLOWS: &str = "It still follows the unfinished work named in its after, since no seat is free beside it and \
                       that work doesn't give way to it: it goes on in that work's thread once it is done. To start it \
                       now, name another working task with insteadOf, or stop one with steer_task stop.";
const STOPPING: &str = "It is first in line and takes the next seat that frees: the work that gave way to it, or was \
                        told to stop, still ends its turn first.";
const OVER: &str = "It is first in line, but more work runs than Threads at once allows (the user wrote to a thread \
                    that had ended, or lowered the number), so even one giving way would leave no seat free: it starts \
                    once enough of it ends.";
const NO_GIVER: &str = "It is first in line, but every seat is taken by work that can't give way (a routine's run or \
                        another bot's request): it starts when one ends. Stop one with steer_task stop to start it now.";
const HELD: &str = "It is first in line, but can't start yet: a run of its routine is under way, or the worktree it \
                    had is still being looked over.";

/// The user stops one of `bot`'s tasks, or every one that is working or waiting (`None`) ([`stop_by`]).
pub fn stop(hub: &Arc<Hub>, bot: &str, id: Option<&str>) -> Result<()> {
    stop_by(hub, bot, id, Party::User)
}

/// Stops one of `bot`'s tasks, or every one that is working or waiting (`None`). What a thread already changed stays.
/// A plan's open start card ends with it: nothing starts from a stopped plan. Work that waited to be taken up again has
/// what it came to before.
pub fn stop_by(hub: &Arc<Hub>, bot: &str, id: Option<&str>, by: Party) -> Result<()> {
    let stopped = tasks::change(hub, bot, |tasks| {
        // An open plan named by its id stops too: between its turns it reads done, but it is still open.
        let named = |i: &Task| id.is_some_and(|id| i.id == id);
        let stoppable = |i: &Task| !i.status.ended() || (named(i) && super::plan::is_open(i));
        if let Some(id) = id
            && !stoppable(find(tasks, id)?)
        {
            bail!("that work has already ended");
        }
        let now = now_ms();
        let live = tasks.iter_mut().filter(|i| stoppable(i) && (id.is_none() || named(i)));
        Ok(live
            .map(|task| {
                let thread = task.thread.clone().filter(|_| task.status == Status::Working);
                // Its turn ended already, and `work_finished` said so then.
                let was_open = super::plan::is_open(task);
                if task.waits_in_thread() {
                    task.result.clone_from(&task.said);
                    task.prior_done = None;
                }
                task.status = Status::Stopped;
                // A plan its bot stops is still news to the user.
                task.stopped_by = Some(by);
                task.ended_at = Some(now);
                // Its report from before is on its way already: that isn't how this ended.
                task.came_to(None);
                // The user stopped a thread of their own: they know, so it isn't news.
                if task.source.is_user() && by == Party::User {
                    task.read_at = Some(now);
                }
                // Under the box's lock, so it comes before any message the user writes to its thread from here,
                // which reopens it: its Stop drops only what waited in the thread until now.
                if let Some(thread) = thread {
                    let _ = hub.stop_bot(&thread);
                }
                (task.clone(), was_open)
            })
            .collect::<Vec<_>>())
    })?;
    for (task, was_open) in stopped {
        if task.kind == Kind::Plan
            && let Some(card) = &task.start_card
        {
            super::plan::start::stopped(hub, bot, &task.id, card);
        }
        // A turn its thread waited to send again once a limit resets stays unsent.
        if let Some(thread) = &task.thread
            && let Err(error) = crate::agent::fallback::resend::let_go(hub, thread)
        {
            tracing::warn!(thread, error = format!("{error:#}"), "couldn't let go of a waiting resend");
        }
        if was_open {
            if let Some(thread) = &task.thread {
                task_over(hub, thread, task.ended_at);
            }
        } else {
            // A routine's run is cancelled; the bot that asked hears its request was stopped.
            ended(hub, bot, &task);
        }
    }
    settle(hub, bot, None);
    Ok(())
}

/// Takes a waiting task, or one that ended, out of the box. A waiting routine run is cancelled, and the bot whose
/// request waited hears it was; so does the app that wrote into a thread set aside since a host restart. One that waits
/// to go on in the thread it has is stopped instead: the work it did there stays.
pub fn drop_task(hub: &Arc<Hub>, bot: &str, id: &str) -> Result<()> {
    if tasks::load(&hub.store, bot).iter().any(|task| task.id == id && task.waits_in_thread()) {
        return stop(hub, bot, Some(id));
    }
    super::archive::bring_back(hub, bot, id)?;
    let dropped = tasks::change(hub, bot, |tasks| {
        let task = find(tasks, id)?.clone();
        if task.status == Status::Working {
            bail!("\"{}\" is being worked on: stop it first", task.title);
        }
        tasks.retain(|i| i.id != id);
        Ok(task)
    })?;
    if dropped.status == Status::Waiting {
        super::outcome::app_answered(hub, &dropped, &dropped.asked);
        sources::deliver(hub, bot, &dropped);
        // The group it came from last heard that it started, and no report will tell it more.
        if let Some(group) = dropped.chat.group() {
            let line = crate::chat::group::work::Line::Stopped;
            crate::chat::group::work::ended(hub, bot, group, &dropped.id, &dropped.title, line, None);
        }
        super::called_off(hub, &dropped, &format!("its task \"{}\" was dropped before it started", dropped.title));
    }
    // A worktree it had from before it gave way goes with it, if nothing was done there; so does a thread's own folder.
    super::worktree::leave(Some(hub), std::slice::from_ref(&dropped));
    super::plain::forget_folders(std::slice::from_ref(&dropped));
    super::plan::forget(std::slice::from_ref(&dropped));
    settle(hub, bot, None);
    Ok(())
}

/// A stopped or failed task goes back to waiting, last, and nobody hears any more what went wrong before. A routine's
/// run isn't done again as it was: the routine runs again, as a new task.
pub fn retry(hub: &Arc<Hub>, bot: &str, id: &str) -> Result<()> {
    super::archive::bring_back(hub, bot, id)?;
    let task = tasks::load(&hub.store, bot).into_iter().find(|i| i.id == id).ok_or_else(|| anyhow!("no such task"))?;
    if !matches!(task.status, Status::Stopped | Status::Failed) {
        bail!("only work that was stopped or failed can be tried again");
    }
    if !task.source.own() {
        return sources::run_again(hub, bot, &task);
    }
    tasks::change(hub, bot, |tasks| {
        let last = tasks::last(tasks);
        let task = find(tasks, id)?;
        if !matches!(task.status, Status::Stopped | Status::Failed) {
            bail!("only work that was stopped or failed can be tried again");
        }
        task.start_over(last);
        Ok(())
    })?;
    // The group it came from heard how it ended: now that it starts again.
    if let Some(group) = task.chat.group() {
        crate::chat::group::work::started(hub, bot, group, &task.id, &task.title);
    }
    settle(hub, bot, None);
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::{Value, json};

    pub fn working(id: &str, started: i64, kind: &str) -> Task {
        serde_json::from_value(json!({
            "id": id, "title": id, "brief": "x", "status": "working", "order": 1, "createdAt": 0,
            "startedAt": started, "source": {"kind": kind}, "thread": format!("t-{id}"),
        }))
        .expect("a task")
    }

    /// A bot on Claude Code at 91% of its five-hour window that slows down there, with `box_` in its box.
    pub fn near_the_limit(max_threads: u8, box_: &[Task]) -> (Arc<Hub>, BotConfig) {
        let hub = crate::chat::calls::context::tests::hub();
        let resets = now_ms() / 1000 + 3600;
        let five_hour = json!({"used_percentage": 91, "resets_at": resets});
        crate::usage::ingest_statusline(&hub, None, &json!({"rate_limits": {"five_hour": five_hour}}));
        let cfg = BotConfig {
            backend: "claude".into(),
            max_threads: Some(max_threads),
            slow_near_limit: true,
            ..crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere")
        };
        hub.store.save_bot(&cfg).expect("saved");
        hub.store.kv_set(&tasks::key("b1"), &serde_json::to_string(box_).expect("json")).expect("saved");
        (hub, cfg)
    }

    fn waits(id: &str, kind: &str) -> Task {
        Task { status: Status::Waiting, order: 2, started_at: None, thread: None, ..working(id, 0, kind) }
    }

    #[test]
    fn near_the_usage_limit_the_user_starts_a_task_anyway_and_the_bot_hears_why_it_waits() {
        let (hub, cfg) = near_the_limit(3, &[working("w", 1, "bot"), waits("q", "bot")]);
        let row = |hub: &Hub| tasks::wire(hub, &cfg)[1]["wait"].clone();
        assert_eq!(row(&hub), json!({"kind": "usage", "agent": "Claude Code"}));
        let lines = tasks::lines(&hub, &cfg, "Your").expect("work");
        assert!(lines.contains("1 of them wait because Claude Code is near its usage limit: over 75%"), "{lines}");
        let note = still_waits(&hub, "b1", "q").expect("it waits");
        assert!(note.contains("near its usage limit") && note.contains("Slow down near usage limit"), "{note}");

        // The bot's own steer_task now leaves it waiting.
        let mut box_ = tasks::load(&hub.store, "b1");
        assert_eq!(cut_in_box(&hub, &cfg, &mut box_, "q", None).expect("steered"), None);
        assert!(!box_[1].past_limit);
        assert_eq!(standing(&hub, &cfg, &box_, "q", None), Some(Standing::Wait(Wait::Usage)));
        // The user's Start anyway starts it beside the working one, which gives nothing up.
        start_anyway_box(&hub, &cfg, &mut box_, "q").expect("started");
        assert!(box_[1].past_limit && box_[0].status == Status::Working && !box_[0].cut_in);
        assert_eq!(standing(&hub, &cfg, &box_, "q", None), Some(Standing::Start));
    }

    #[test]
    fn a_task_started_anyway_with_every_seat_taken_closes_no_thread() {
        // A thread the user started takes no seat: near the limit it waits for usage, not for the one seat.
        let (hub, cfg) = near_the_limit(1, &[working("w", 1, "bot"), waits("u", "user")]);
        let mut box_ = tasks::load(&hub.store, "b1");
        assert_eq!(standing(&hub, &cfg, &box_, "u", None), Some(Standing::Wait(Wait::Usage)));
        start_anyway_box(&hub, &cfg, &mut box_, "u").expect("started");
        assert!(box_[1].past_limit && box_[0].status == Status::Working && !box_[0].cut_in);
        // A Start anyway that arrives after the last seat was taken (another app started one first) leaves it
        // waiting first for a seat: no thread gives way, whatever the usage reads by then.
        let (hub, cfg) = near_the_limit(1, &[working("w", 1, "bot"), waits("p", "bot"), waits("q", "bot")]);
        let mut box_ = tasks::load(&hub.store, "b1");
        assert_eq!(tasks::wire(&hub, &cfg)[2]["wait"], json!({"kind": "behind", "ahead": 1}));
        start_anyway_box(&hub, &cfg, &mut box_, "q").expect("moved");
        assert!(box_[2].past_limit && box_[0].status == Status::Working && !box_[0].cut_in);
        assert_eq!(standing(&hub, &cfg, &box_, "q", None), Some(Standing::Wait(Wait::Next)));
        // Cut in still makes a thread give way.
        assert_eq!(cut_in_box(&hub, &cfg, &mut box_, "q", None).expect("cut in"), Some("t-w".into()));
        assert!(box_[0].cut_in);
    }

    #[test]
    fn a_task_that_starts_over_takes_back_what_went_wrong_before() {
        let report = |at: i64, outcome: Value| -> super::super::Report {
            serde_json::from_value(json!({"task": "q", "title": "q", "outcome": outcome, "hops": 0, "at": at}))
                .expect("a report")
        };
        // The user may have stopped or lost it in its thread after a report that nobody has read either.
        for (last, still) in
            [(json!({"Err": "It could not start."}), vec![1]), (json!({"Ok": "It passes."}), vec![1, 3])]
        {
            let over = Task {
                status: Status::Failed,
                earlier: vec![report(1, json!({"Ok": "It builds."})), report(2, json!({"Err": "It was cut off."}))],
                report: Some(report(3, last)),
                ..waits("q", "bot")
            };
            let (hub, _) = near_the_limit(1, &[working("w", 1, "bot"), over]);
            retry(&hub, "b1", "q").expect("waits again");
            let task = &tasks::load(&hub.store, "b1")[1];
            assert_eq!(task.status, Status::Waiting);
            let unread: Vec<_> = task.unread().map(|report| report.at).collect();
            assert_eq!(unread, still, "what it did before is still read");
        }
    }

    #[test]
    fn the_users_thread_never_gives_way() {
        let hub = crate::chat::calls::context::tests::hub();
        let mut tasks = [working("a", 1, "bot"), working("u", 2, "user")];
        assert_eq!(
            giver(&hub, &mut tasks, None, None).expect("picked").as_deref(),
            Some("a"),
            "it holds no seat to free"
        );
        assert!(giver(&hub, &mut tasks, Some("u"), None).is_err(), "not when named either");
        assert_eq!(giver(&hub, &mut tasks, Some("a"), None).expect("named").as_deref(), Some("a"));
    }

    #[test]
    fn the_work_a_task_follows_never_gives_way_to_it() {
        let hub = crate::chat::calls::context::tests::hub();
        let mut tasks = [working("a", 1, "bot"), working("b", 2, "bot")];
        assert_eq!(
            giver(&hub, &mut tasks, None, Some("b")).expect("picked").as_deref(),
            Some("a"),
            "not the last started"
        );
        let refused = giver(&hub, &mut tasks, Some("b"), Some("b")).expect_err("named");
        assert!(refused.to_string().contains("the work it follows"), "{refused}");
        assert_eq!(giver(&hub, &mut tasks[1..], None, Some("b")).expect("none").as_deref(), None);
    }

    /// A thread that only waits for an answer holds no seat, so another gives way, also where it is the one that began
    /// last.
    #[test]
    fn work_that_only_waits_never_gives_way() {
        let (hub, _) = near_the_limit(1, &[working("a", 1, "bot"), working("w", 2, "bot"), waits("q", "bot")]);
        let asked = crate::store::rounds::Question {
            waiter: Some("t-w".into()),
            ..crate::store::rounds::Question::for_test("ask", "b1")
        };
        hub.change_rounds(|c| c.save(&asked)).expect("asked");
        hub.set_runtime("t-a", |r| r.status = crate::hub::BotStatus::Working);
        let mut box_ = tasks::load(&hub.store, "b1");
        let refused = giver(&hub, &mut box_, Some("w"), None).expect_err("it has no seat to give");
        assert!(refused.to_string().contains("only waits for an answer"), "{refused}");
        assert_eq!(giver(&hub, &mut box_, None, None).expect("picked").as_deref(), Some("a"));
    }

    #[test]
    fn a_task_that_stops_following_finds_the_project_down_the_chain() {
        // A works in /api; B follows A and hasn't joined it yet, so it names none; C follows B.
        let mut a = working("a", 1, "bot");
        a.setup.cwd = Some("/projects/api".into());
        let follow = |id: &str, before: &str| {
            let mut task = working(id, 2, "bot");
            task.status = Status::Waiting;
            task.after = Some(before.into());
            task
        };
        let mut tasks = [a, follow("b", "a"), follow("c", "b")];
        stop_following(&mut tasks, "c").expect("found");
        assert_eq!((tasks[2].after.as_deref(), tasks[2].setup.cwd.as_deref()), (None, Some("/projects/api")));
        // B started on its own after A was stopped: in the bot's default project, which C takes too.
        tasks[0].status = Status::Stopped;
        tasks[1].status = Status::Working;
        tasks[2].after = Some("b".into());
        tasks[2].setup.cwd = None;
        stop_following(&mut tasks, "c").expect("found");
        assert_eq!(tasks[2].setup.cwd, None);
        // So does a chain through a task that was stopped before it started.
        tasks[1].status = Status::Waiting;
        tasks[2].after = Some("b".into());
        stop_following(&mut tasks, "c").expect("found");
        assert_eq!(tasks[2].setup.cwd, None);
        // A loop in the chain ends the look: the bot's default project.
        let mut looped = [follow("x", "y"), follow("y", "x"), follow("z", "x")];
        stop_following(&mut looped, "z").expect("found");
        assert_eq!(looped[2].setup.cwd, None);
    }

    #[test]
    fn a_task_that_stops_following_keeps_the_project_of_the_work_it_followed() {
        let mut before = working("a", 1, "bot");
        before.setup.cwd = Some("/projects/api".into());
        let mut next = working("b", 2, "bot");
        next.status = Status::Waiting;
        next.after = Some("a".into());
        let mut tasks = [before, next];
        stop_following(&mut tasks, "b").expect("found");
        assert_eq!((tasks[1].after.as_deref(), tasks[1].setup.cwd.as_deref()), (None, Some("/projects/api")));
    }
}
