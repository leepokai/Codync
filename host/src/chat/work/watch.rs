//! The watchdog's look at working tasks ([watchdog](../../../../docs/features/work.md#watchdog)): every five minutes,
//! code alone reads each one's thread. A thread whose turn repeats one tool call, keeps failing, churns through many
//! short calls without a long one or has shown nothing new for an hour gets its bot a turn in its chat to look at it
//! (`Cmd::Watchdog`), at most once a look, or as seldom as the bot's `limits.watchdogWakes` says when the user turned
//! that on. So does one still at work past its soft time budget, and one whose whole fallback chain failed and that
//! waits for a usage limit to reset — until then nothing of it moves, and without the wake nobody knows. A card of
//! its that has waited on the user for two hours reminds them, once. Only a turn is looked at for loops, failures and
//! quiet: a thread whose work runs in the background, or that waits on someone, is never taken for stuck. A routine's
//! run and another bot's request aren't watched so: their result has an owner other than the bot's chat. Every working
//! task's report the host asked for (`settling`) is held to its deadline, and one in no phase at all is reported as
//! a bug. On the same beat, apart from the look, `overlap` finds threads whose changes would conflict.

use super::phase::{self, Await, Phase};
use super::tasks::{self, Task};
use super::{Status, overlap, prompts};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::agent::fallback;
use crate::analytics::{self, Event};
use crate::hub::{BotStatus, Hub};
use crate::remote::push::{self, AlertKind, AlertSource};
use crate::store::{BotConfig, Entry, EntryKind, Store, now_ms};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// How often the watchdog looks; `CODYNC_WORK_WATCH_SECS` sets it for the end-to-end test.
const EVERY: Duration = Duration::from_mins(5);
/// The same tool call this many times in a row in a turn is a loop.
const LOOP: usize = 6;
/// Failed tool calls in a row in a turn.
const FAILS: usize = 5;
const MINUTE: i64 = 60_000;
/// A turn with no new or changed step this long is quiet.
const QUIET: i64 = 60 * MINUTE;
/// A card that has waited on the user this long reminds them, once.
const CARD: i64 = 120 * MINUTE;
/// A task actively at work this long (its thread's turn or its background work, never a wait on someone) is past
/// its soft budget: the bot is asked to close it out or steer it, once. Two hours: real tasks often take one, so a
/// shorter budget would cry wolf over ordinary work; nothing is stopped either way, the wake only tells.
const BUDGET: i64 = 120 * MINUTE;
/// Churn is rapid short tool calls that don't let up: this many in the last [`CHURN_WINDOW`] of a turn.
const CHURN_CALLS: usize = 120;
/// The stretch of a turn churn is measured over. 120 calls in 20 minutes is one every ten seconds.
const CHURN_WINDOW: i64 = 20 * MINUTE;
/// And spanning at least this long, so a short burst of bulk edits (a rename across many files) isn't one.
const CHURN_SPAN: i64 = 15 * MINUTE;
/// A call shorter than this is short. A build or a test suite is one long call, which churn never has.
const CHURN_SHORT: i64 = 2 * MINUTE;
/// Once woken for churn, a thread isn't woken for it again this soon: the bot looked and passed, or steered it.
const CHURN_COOLDOWN: i64 = 120 * MINUTE;
/// A thread's newest entries a look reads. Churn needs a stretch of them ([`CHURN_WINDOW`]), not only the last few.
const RECENT: i64 = 800;
/// How much of a tool call's title the bot is told.
const TITLE: usize = 120;

/// What looks wrong with a working thread's turn.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Signal {
    /// Its turn's last [`LOOP`] tool calls are one call with one result, of this title.
    Looping(String),
    /// Its turn's last [`FAILS`] tool calls failed: their titles, oldest first.
    Failing(Vec<String>),
    /// Its turn has shown no new step for so many minutes, with no tool call running.
    Quiet(i64),
    /// Its turn keeps making short tool calls without letting up: how many in the last [`CHURN_WINDOW`], and over
    /// how many minutes. Neither a loop nor a stall: the calls are diverse and continuous, so nothing else sees it.
    Churning { calls: usize, minutes: i64 },
}

impl Signal {
    /// `watchdog_flagged`'s `signal`.
    fn name(&self) -> &'static str {
        match self {
            Self::Looping(_) => "looping",
            Self::Failing(_) => "failing",
            Self::Quiet(_) => "quiet",
            Self::Churning { .. } => "churning",
        }
    }

    /// What shows it, in words for the bot.
    fn evidence(&self) -> String {
        match self {
            Self::Looping(title) => format!("it has called \"{title}\" {LOOP} times in a row"),
            Self::Failing(titles) => {
                let titles: Vec<String> = titles.iter().map(|title| format!("\"{title}\"")).collect();
                format!("its last {} tool calls failed ({})", titles.len(), titles.join(", "))
            }
            Self::Quiet(minutes) => format!("its turn has shown no new step for {minutes} minutes"),
            Self::Churning { calls, minutes } => format!(
                "it has made {calls} tool calls in {minutes} minutes, nearly all short ones: continuous rapid \
                 activity with nothing long-running (a build, a test suite), the shape of work that has lost its way \
                 rather than of work getting done"
            ),
        }
    }
}

/// Why a flag woke no one (`watchdog_flagged`'s `reason`).
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Skip {
    /// The bot was woken for this thread more recently than its watchdog limit allows (`limits.watchdogWakes`).
    Cooldown,
    /// The chat's own agent rests (`agent::fallback::rest`).
    Rests,
    /// The bot's agent is near its usage limit.
    NearLimit,
}

/// What a flag did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    /// A turn in the bot's chat.
    Woke,
    /// A push to the user.
    Reminded,
    /// Neither, for this reason.
    Skipped(Skip),
}

impl Action {
    /// `watchdog_flagged`'s properties for a flag of `signal` that did this.
    fn properties(self, signal: &str) -> Map<String, Value> {
        let (action, reason) = match self {
            Self::Woke => ("woke", None),
            Self::Reminded => ("reminded", None),
            Self::Skipped(reason) => ("skipped", Some(reason)),
        };
        let mut properties = Map::from_iter([("signal".into(), signal.into()), ("action".into(), action.into())]);
        if let Some(reason) = reason {
            properties.insert("reason".into(), json!(reason));
        }
        properties
    }
}

/// What the watchdog remembers while the host runs (`Work::watch`).
#[derive(Default)]
pub(super) struct Memory {
    /// Thread → when its bot was last woken for it.
    woke: HashMap<String, i64>,
    /// Thread → why its last flag woke no one, so each reason is counted once in a row.
    skipped: HashMap<String, Skip>,
    /// The cards the user was reminded of.
    reminded: HashSet<String>,
    /// Threads found in no phase at the last look: found so again, they are reported (`thread_phase_invalid`) once.
    phaseless: HashMap<String, bool>,
    /// Thread → when its bot was last woken for its churning, so a thread the bot passed on isn't asked again at
    /// every look (its calls don't stop being many and short just because they are legitimate).
    churned: HashMap<String, i64>,
    /// Tasks whose bot was told they are past their time budget: once each, while the host runs. By task, not by
    /// thread: a task added with `after` can take its predecessor's thread at once, and the new task has its own
    /// warning coming.
    budgeted: HashSet<String>,
    /// Task → the active time its looks have seen so far: the budget counts stretches in a turn or in background
    /// work, never a wait, however long someone else holds the task.
    active: HashMap<String, ActiveWork>,
    /// Thread → the reset time (`fallback::resend::pending`) its bot was woken for. The same wait doesn't wake it
    /// again; a death after the next one does — that is the news, as in the incident this is for.
    chain_wakes: HashMap<String, i64>,
}

/// One task's active time as the looks have seen it: closed stretches in `done_ms`, plus the current one from
/// `since` while its thread works. A look is five minutes apart, so a stretch is counted to the look that saw it
/// end, which is as fine as a soft budget needs.
#[derive(Default)]
struct ActiveWork {
    done_ms: i64,
    since: Option<i64>,
    /// When the last look saw this task: what a sleep banks a stretch up to, so work counted before it is kept and
    /// only the time asleep itself is not work.
    seen_at: i64,
}

impl ActiveWork {
    /// This look's `phase` at `now` (`awake`: since when the computer has been awake, so time asleep, when nothing
    /// ran, is not counted either): the active milliseconds seen so far.
    fn observe(&mut self, phase: Option<Phase>, awake: i64, now: i64) -> i64 {
        if self.since.is_some() && self.seen_at < awake {
            let since = self.since.expect("some");
            self.done_ms += self.seen_at - since;
            self.since = None;
        }
        self.seen_at = now;
        if matches!(phase, Some(Phase::Turn | Phase::Background)) {
            if self.since.is_none() {
                let _ = self.since.insert(now.max(awake));
            }
        } else if let Some(since) = self.since.take() {
            self.done_ms += now - since;
        }
        self.done_ms + self.since.map_or(0, |since| now - since)
    }
}

/// One of a bot's tasks that looks stuck, for a turn in its chat (`Cmd::Watchdog`).
pub struct Stuck {
    task: String,
    thread: String,
    /// What shows it, in words for the bot.
    evidence: String,
}

impl Stuck {
    /// The thread that looks stuck.
    pub fn thread(&self) -> &str {
        &self.thread
    }

    /// The prompt of `bot`'s turn for it and the hops a task added there carries on; none once the task no longer
    /// works on that thread (it ended, or was set aside), which leaves nothing to look at.
    pub fn turn(&self, store: &Store, bot: &str) -> Option<(String, u8)> {
        let tasks = tasks::load(store, bot);
        let task = tasks::of_thread(&tasks, &self.thread).filter(|task| task.id == self.task)?;
        Some((prompts::stuck(task, &self.evidence), task.hops))
    }
}

/// Looks at every bot's working tasks every [`EVERY`], for as long as the host runs.
pub(super) fn start(hub: &Arc<Hub>) {
    // Unit tests run without a runtime: no timer.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let every =
        std::env::var("CODYNC_WORK_WATCH_SECS").ok().and_then(|s| s.parse().ok()).map_or(EVERY, Duration::from_secs);
    let hub = Arc::downgrade(hub);
    runtime.spawn(async move {
        let mut awake = now_ms();
        let mut last = awake;
        loop {
            tokio::time::sleep(every).await;
            let Some(hub) = hub.upgrade() else { return };
            let now = now_ms();
            // A turn shows nothing while the computer sleeps.
            if crate::watchdog::slept(last, now, every) {
                awake = now;
            }
            last = now;
            overlap::start(&hub);
            if let Err(error) = tokio::task::spawn_blocking(move || look(&hub, awake)).await {
                tracing::warn!(error = format!("{error:#}"), "the watchdog's look failed");
            }
        }
    });
}

/// One look at every bot's working tasks; `awake`: since when the computer has been awake.
fn look(hub: &Arc<Hub>, awake: i64) {
    let now = now_ms();
    let (mut threads, mut cards, mut seen) = (HashSet::new(), HashSet::new(), HashSet::new());
    for bot in tasks::bots(&hub.store) {
        let Some(cfg) = hub.store.bot(&bot).ok().flatten().filter(|row| !row.deleted).map(|row| row.config) else {
            continue;
        };
        for task in tasks::load(&hub.store, &bot).into_iter().filter(|i| i.status == Status::Working) {
            let Some(thread) = task.thread.clone() else { continue };
            threads.insert(thread.clone());
            seen.insert(task.id.clone());
            let phase = phase::of(hub, &task);
            let active_ms = {
                let mut memory = hub.work.watch.locked();
                memory.active.entry(task.id.clone()).or_default().observe(phase, awake, now)
            };
            if !hold_to_phase(hub, &bot, &task, &thread, phase, now) || !task.source.is_bot() {
                continue;
            }
            let open = hub.store.open_cards(&bot, &thread).unwrap_or_else(|error| {
                tracing::warn!(thread, error = format!("{error:#}"), "couldn't read a thread's cards");
                Vec::new()
            });
            cards.extend(open.iter().map(|card| card.id.clone()));
            let open: Vec<Entry> = {
                let memory = hub.work.watch.locked();
                open.into_iter().filter(|card| !memory.reminded.contains(&card.id)).collect()
            };
            if let Some((card, asks)) = overdue_card(&open, now) {
                remind(hub, &cfg, card, &asks);
            } else if !supervised(hub, &cfg, &task, &thread, phase, active_ms, now) {
                act(hub, &cfg, &task, &thread, see(hub, &thread, phase, awake, now), now);
            }
        }
    }
    // What is no longer watched is forgotten.
    let mut memory = hub.work.watch.locked();
    memory.woke.retain(|thread, _| threads.contains(thread));
    memory.skipped.retain(|thread, _| threads.contains(thread));
    memory.phaseless.retain(|thread, _| threads.contains(thread));
    memory.reminded.retain(|card| cards.contains(card));
    memory.churned.retain(|thread, _| threads.contains(thread));
    memory.budgeted.retain(|task| seen.contains(task));
    memory.active.retain(|task, _| seen.contains(task));
    memory.chain_wakes.retain(|thread, _| threads.contains(thread));
}

/// The wakes nothing in the thread's steps shows: its whole fallback chain dead while it waits for a limit's reset
/// (the incident this is for: a thread can wait hours so, looking for all the world as if it were working), and its
/// task past its soft time budget while it actively works. Whether either applied — one wake a look, woken or held
/// back; the thread's own steps are read another time.
fn supervised(
    hub: &Hub,
    cfg: &BotConfig,
    task: &Task,
    thread: &str,
    phase: Option<Phase>,
    active_ms: i64,
    now: i64,
) -> bool {
    // A resend for a time (`pending`), not for the network: every agent of the chain rests for a limit. The network
    // being down is neither a chain's death nor anything the bot could act on, and the outage is plain to the user.
    if phase == Some(Phase::Awaiting(Await::Resend))
        && let Some(at) = fallback::resend::pending(&hub.store, thread)
        && hub.work.watch.locked().chain_wakes.get(thread).copied() != Some(at)
    {
        let wait = fallback::carry::in_words(at - now);
        let evidence = format!(
            "no agent in its fallback chain can answer it now and it only waits for the first one's usage limit to \
             reset: its messages go out again by themselves in {wait}, but until then nothing of it moves — it \
             looks as if it were working and it is not"
        );
        if let Some(action) = wake(hub, cfg, task, thread, &evidence, now) {
            if action == Action::Woke {
                hub.work.watch.locked().chain_wakes.insert(thread.to_owned(), at);
            }
            analytics::capture(hub, Event::WatchdogFlagged, action.properties("chain_exhausted"));
        }
        return true;
    }
    if matches!(phase, Some(Phase::Turn | Phase::Background))
        && let Some(minutes) = over_budget(active_ms)
        && !hub.work.watch.locked().budgeted.contains(&task.id)
    {
        let evidence = format!(
            "it has been actively at work for {minutes} minutes without finishing, past the two-hour budget of a \
             background task: nothing interrupts work that goes on and on, so this is the check on it"
        );
        if let Some(action) = wake(hub, cfg, task, thread, &evidence, now) {
            if action == Action::Woke {
                hub.work.watch.locked().budgeted.insert(task.id.clone());
            }
            analytics::capture(hub, Event::WatchdogFlagged, action.properties("over_budget"));
        }
        return true;
    }
    false
}

/// How many minutes of actively working `active_ms` is past its soft budget, if it is: the time in a turn or in
/// background work as the looks saw it ([`ActiveWork`]), never a wait on someone (the user, a reset, an answer),
/// however long that took — counting from when the task started would spend ten minutes of work and a three-hour
/// wait as hours at work, and warn the moment the wait ends.
fn over_budget(active_ms: i64) -> Option<i64> {
    (active_ms >= BUDGET).then_some(active_ms / MINUTE)
}

/// Holds `task` of `bot` to its thread's `phase`: a report asked for and overdue fails the task (`work::overdue`); no
/// phase at all, found twice in a row (a message between turns is one), is reported once as a bug. Whether to look at
/// the thread further.
fn hold_to_phase(hub: &Arc<Hub>, bot: &str, task: &Task, thread: &str, phase: Option<Phase>, now: i64) -> bool {
    let mut memory = hub.work.watch.locked();
    if phase.is_some() {
        memory.phaseless.remove(thread);
    }
    match phase {
        Some(Phase::Settling) => {
            if task.settling.is_some_and(|s| s.overdue(phase::busy(hub, thread), now)) {
                drop(memory);
                super::overdue(hub, bot, thread);
                return false;
            }
            true
        }
        None => {
            match memory.phaseless.get(thread).copied() {
                None => {
                    memory.phaseless.insert(thread.to_owned(), false);
                }
                Some(false) => {
                    memory.phaseless.insert(thread.to_owned(), true);
                    drop(memory);
                    tracing::warn!(thread, task = task.id, "a working task's thread is in no phase");
                    phase::invalid(hub, thread, "watchdog");
                }
                Some(true) => {}
            }
            false
        }
        Some(_) => true,
    }
}

/// What looks wrong with `thread` now, in `phase`, if anything: only a running turn is looked at, the one writing its
/// report included.
fn see(hub: &Hub, thread: &str, phase: Option<Phase>, awake: i64, now: i64) -> Option<Signal> {
    let rt = hub.runtime(thread);
    let running = matches!(phase, Some(Phase::Turn | Phase::Settling)) && rt.status == BotStatus::Working;
    let turn = rt.started_at.filter(|_| running);
    let entries = hub
        .store
        .history(thread, i64::MAX, RECENT)
        .inspect_err(|error| tracing::warn!(thread, error = format!("{error:#}"), "couldn't read a thread's steps"))
        .ok()?;
    signal(&entries, turn, awake, now)
}

/// What looks wrong with a working thread at `now`, if anything. `entries`: its newest transcript entries, oldest
/// first; `turn`: when its running turn began (none while no turn runs, or while it waits on someone); `awake`: since
/// when the computer has been awake.
fn signal(entries: &[Entry], turn: Option<i64>, awake: i64, now: i64) -> Option<Signal> {
    // A thread between turns has nothing running to look at.
    let start = turn?;
    let steps: Vec<&Entry> = entries.iter().filter(|e| e.created_at >= start).collect();
    let calls: Vec<&Entry> = steps.iter().copied().filter(|e| e.kind == EntryKind::Tool.as_str()).collect();
    let last = |n: usize| calls.get(calls.len().saturating_sub(n)..).filter(|last| last.len() == n);
    let title = |e: &Entry| codync_agent::acp::truncate(e.data["title"].as_str().unwrap_or_default(), TITLE);
    // One call with one result: a title can leave the call's arguments out (an MCP tool's is its name alone), and a
    // call with no title of its own (`agent::bot::updates` names it "Tool") is no call in particular.
    // ponytail: a call run again whose output changes each time (a timing, a temporary path) isn't seen looping; a hash
    // of the call's `rawInput` kept on its entry would tell the same call by its arguments.
    let same =
        |a: &Entry, b: &Entry| ["title", "output", "diffs", "locations"].iter().all(|k| a.data[*k] == b.data[*k]);
    if let Some(repeated) = last(LOOP)
        && repeated[0].data["title"] != "Tool"
        && repeated.iter().all(|e| same(e, repeated[0]))
    {
        return Some(Signal::Looping(title(repeated[0])));
    }
    if let Some(failed) = last(FAILS)
        && failed.iter().all(|e| e.data["status"] == "failed")
    {
        return Some(Signal::Failing(failed.iter().map(|e| title(e)).collect()));
    }
    if let Some(churning) = churning(&calls, now) {
        return Some(churning);
    }
    // A tool call still running (a long build) is not silence.
    let running = calls.iter().any(|e| matches!(e.data["status"].as_str(), Some("pending" | "in_progress")));
    let shown = steps.iter().map(|e| e.updated_at).max().unwrap_or(start).max(start).max(awake);
    (!running && now - shown >= QUIET).then(|| Signal::Quiet((now - shown) / MINUTE))
}

/// Whether `calls` (a turn's tool calls, oldest first) are churn at `now`: at least [`CHURN_CALLS`] finished calls
/// in the last [`CHURN_WINDOW`], spread over [`CHURN_SPAN`] or more, almost every one of them short. The signature
/// of a thread that has lost its way is many *different short* calls in rapid succession for a long stretch; real
/// work either lets up (fewer calls over the stretch), runs long ones (a build, a test suite: one call, minutes
/// each) or both, and a single bulk burst (renaming a symbol across many files) doesn't span the minutes.
fn churning(calls: &[&Entry], now: i64) -> Option<Signal> {
    let done: Vec<&&Entry> = calls
        .iter()
        .filter(|e| matches!(e.data["status"].as_str(), Some("completed" | "failed")))
        .filter(|e| now - e.created_at < CHURN_WINDOW)
        .collect();
    if done.len() < CHURN_CALLS {
        return None;
    }
    let span = done.last().expect("enough").created_at - done.first().expect("enough").created_at;
    if span < CHURN_SPAN {
        return None;
    }
    let short = done.iter().filter(|e| e.updated_at - e.created_at < CHURN_SHORT).count();
    if short * 100 < done.len() * 85 {
        return None;
    }
    Some(Signal::Churning { calls: done.len(), minutes: span / MINUTE })
}

/// The first of a thread's `cards` (in its bot's chat, waiting on the user, not reminded of yet, oldest first) that
/// has waited for [`CARD`] at `now`: its id, and what it asks.
fn overdue_card(cards: &[Entry], now: i64) -> Option<(&str, String)> {
    let card = cards.iter().find(|card| now - card.created_at >= CARD)?;
    let asks = card.data["title"].as_str().or_else(|| card.data["question"].as_str()).unwrap_or_default();
    Some((&card.id, codync_agent::acp::truncate(asks, TITLE)))
}

/// Reminds the user, once, of card `id` (asking `asks`), from the bot's chat, where the card is: a thread alerts no
/// one itself.
fn remind(hub: &Hub, cfg: &BotConfig, id: &str, asks: &str) {
    hub.work.watch.locked().reminded.insert(id.to_owned());
    push::notify(
        hub,
        cfg,
        None,
        &format!("{} needs you", cfg.name),
        asks,
        AlertKind::NeedsInput,
        AlertSource::Card,
        None,
    );
    analytics::capture(hub, Event::WatchdogFlagged, Action::Reminded.properties("card"));
}

/// Acts on what the look at `task`'s `thread` saw: something wrong wakes the bot. Churn alone of the flags keeps
/// being true after the bot looked and passed — its calls stay many and short however fine they are — so it is
/// woken for it at most once in [`CHURN_COOLDOWN`].
fn act(hub: &Hub, cfg: &BotConfig, task: &Task, thread: &str, signal: Option<Signal>, now: i64) {
    let Some(signal) = signal else {
        // Fine again: a later flag's reason to wait is counted anew.
        hub.work.watch.locked().skipped.remove(thread);
        return;
    };
    if matches!(signal, Signal::Churning { .. })
        && hub.work.watch.locked().churned.get(thread).is_some_and(|at| now - at < CHURN_COOLDOWN)
    {
        return;
    }
    if let Some(action) = wake(hub, cfg, task, thread, &signal.evidence(), now) {
        if action == Action::Woke && matches!(signal, Signal::Churning { .. }) {
            hub.work.watch.locked().churned.insert(thread.to_owned(), now);
        }
        analytics::capture(hub, Event::WatchdogFlagged, action.properties(signal.name()));
    }
}

/// Wakes `cfg` for `task`, whose `thread` needs a look (`evidence` says why): a turn in its chat, behind what the
/// user wrote there.
/// Answers what to count: the wake, or what held it back the first time in a row; none when it couldn't be handed
/// over (logged).
fn wake(hub: &Hub, cfg: &BotConfig, task: &Task, thread: &str, evidence: &str, now: i64) -> Option<Action> {
    if let Some(skip) = held(hub, cfg, thread, now) {
        let again = hub.work.watch.locked().skipped.insert(thread.to_owned(), skip) == Some(skip);
        return (!again).then_some(Action::Skipped(skip));
    }
    let stuck = Stuck { task: task.id.clone(), thread: thread.to_owned(), evidence: evidence.to_owned() };
    if let Err(error) = hub.send_cmd(&cfg.id, Cmd::Watchdog(stuck)) {
        let error = format!("{error:#}");
        tracing::warn!(bot = %cfg.id, task = task.id, error, "couldn't wake a bot for a stuck task");
        return None;
    }
    let mut memory = hub.work.watch.locked();
    memory.woke.insert(thread.to_owned(), now);
    memory.skipped.remove(thread);
    Some(Action::Woke)
}

/// Why `cfg` isn't woken for `thread` at `now`, if it isn't: it was within the minutes its watchdog limit sets (when
/// on), the chat's own agent rests, or that agent is past its background brake.
fn held(hub: &Hub, cfg: &BotConfig, thread: &str, now: i64) -> Option<Skip> {
    let apart = cfg.limits.cap(crate::store::LimitKey::WatchdogWakes).map(|minutes| i64::from(minutes) * MINUTE);
    let woke = hub.work.watch.locked().woke.get(thread).copied();
    if let (Some(apart), Some(at)) = (apart, woke)
        && now - at < apart
    {
        Some(Skip::Cooldown)
    } else if fallback::rest::get(&hub.store, &fallback::login::of(cfg), now).is_some() {
        Some(Skip::Rests)
    } else if crate::usage::background_waits(hub, cfg) {
        Some(Skip::NearLimit)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::Lane;

    const HOUR: i64 = 60 * MINUTE;
    /// When the turn under test began, and the look's time.
    const START: i64 = 1_000_000;
    const NOW: i64 = START + 3 * HOUR;

    fn entry(kind: EntryKind, at: i64, data: Value) -> Entry {
        Entry {
            id: format!("e{at}"),
            seq: at,
            bot_id: "thread-1".into(),
            rev: at,
            kind: kind.as_str().into(),
            turn: 1,
            data,
            created_at: at,
            updated_at: at,
        }
    }

    /// Tool calls of the turn, one a minute up to just now, each `(title, status)`.
    fn calls(calls: &[(&str, &str)]) -> Vec<Entry> {
        let first = NOW - i64::try_from(calls.len()).expect("a few") * MINUTE;
        let at = |i: usize| first + i64::try_from(i).expect("a few") * MINUTE;
        calls
            .iter()
            .enumerate()
            .map(|(i, (title, status))| entry(EntryKind::Tool, at(i), json!({"title": title, "status": status})))
            .collect()
    }

    fn look_at(entries: &[Entry]) -> Option<Signal> {
        signal(entries, Some(START), START, NOW)
    }

    #[test]
    fn a_turn_that_makes_one_call_again_and_again_loops() {
        let same = [("Read build.log", "completed"); LOOP];
        assert_eq!(look_at(&calls(&same)), Some(Signal::Looping("Read build.log".into())));
        assert_eq!(look_at(&calls(&same[1..])), None, "five times is not yet a loop");
        let mut varied = same;
        varied[2].0 = "Edit main.rs";
        assert_eq!(look_at(&calls(&varied)), None);
        // One tool with other arguments each time: an MCP tool's title is its name alone.
        let mut queries = calls(&[("mcp__posthog__exec", "completed"); LOOP]);
        for (n, query) in queries.iter_mut().enumerate() {
            query.data["output"] = json!(format!("{n} rows"));
        }
        assert_eq!(look_at(&queries), None);
        assert_eq!(look_at(&calls(&[("Tool", "completed"); LOOP])), None, "no title of its own");
        // The same calls in the turn before this one don't count.
        let before = calls(&same);
        assert_eq!(signal(&before, Some(NOW), START, NOW), None);
    }

    #[test]
    fn a_turn_whose_calls_keep_failing_is_failing() {
        let failing = [
            ("npm test", "failed"),
            ("npm run build", "failed"),
            ("npm test", "failed"),
            ("tsc", "failed"),
            ("npm test", "failed"),
        ];
        let titles: Vec<String> = failing.iter().map(|(t, _)| (*t).to_owned()).collect();
        assert_eq!(look_at(&calls(&failing)), Some(Signal::Failing(titles)));
        let mut one_passed = failing;
        one_passed[3].1 = "completed";
        assert_eq!(look_at(&calls(&one_passed)), None);
    }

    #[test]
    fn a_turn_silent_for_an_hour_is_quiet_unless_a_call_runs_or_the_user_is_asked() {
        let silent = vec![entry(EntryKind::Agent, NOW - 61 * MINUTE, json!({"text": "Building…"}))];
        assert_eq!(look_at(&silent), Some(Signal::Quiet(61)));
        // Something changed since: a step's update counts as much as a new one.
        let updated = vec![Entry { updated_at: NOW - MINUTE, ..silent[0].clone() }];
        assert_eq!(look_at(&updated), None);
        // A long build is not stuck.
        let building = calls(&[("cargo build", "in_progress")]);
        let building = vec![Entry { created_at: NOW - 2 * HOUR, updated_at: NOW - 2 * HOUR, ..building[0].clone() }];
        assert_eq!(look_at(&building), None);
        // A thread waiting on the user, or between turns, has nothing to say.
        assert_eq!(signal(&silent, None, START, NOW), None);
        // The computer woke 10 minutes ago: the hour counts from there.
        assert_eq!(signal(&silent, Some(START), NOW - 10 * MINUTE, NOW), None);
        // A turn that never showed a step is timed from its start.
        assert_eq!(look_at(&[]), Some(Signal::Quiet(180)));
    }

    #[test]
    fn a_card_left_two_hours_is_overdue() {
        let card = |at: i64| entry(EntryKind::Permission, at, json!({"title": "Run the tests", "status": "pending"}));
        let waited = [card(NOW - 2 * HOUR)];
        assert_eq!(overdue_card(&waited, NOW), Some((waited[0].id.as_str(), "Run the tests".into())));
        assert_eq!(overdue_card(&[card(NOW - HOUR)], NOW), None, "an hour is not yet");
        let question = [entry(EntryKind::Notice, NOW - 3 * HOUR, json!({"decision": true, "question": "Which?"}))];
        assert_eq!(overdue_card(&question, NOW).map(|(_, asks)| asks), Some("Which?".into()), "a choice card");
    }

    #[test]
    fn the_bot_is_told_what_shows_its_task_stuck() {
        assert_eq!(Signal::Looping("Read x".into()).evidence(), "it has called \"Read x\" 6 times in a row");
        let failing = Signal::Failing(vec!["a".into(), "b".into()]);
        assert_eq!(failing.evidence(), "its last 2 tool calls failed (\"a\", \"b\")");
        assert_eq!(Signal::Quiet(75).evidence(), "its turn has shown no new step for 75 minutes");
    }

    #[test]
    fn a_flag_counts_its_signal_what_it_did_and_why_not() {
        let counted = |action: Action, signal: &str| Value::Object(action.properties(signal));
        assert_eq!(counted(Action::Woke, "looping"), json!({"signal": "looping", "action": "woke"}));
        assert_eq!(counted(Action::Reminded, "card"), json!({"signal": "card", "action": "reminded"}));
        let held = json!({"signal": "quiet", "action": "skipped", "reason": "near_limit"});
        assert_eq!(counted(Action::Skipped(Skip::NearLimit), "quiet"), held);
    }

    /// Bot `b1` with a working task on `thread-1` (`source`: its kind, none for its own), whose turn has made the
    /// same call six times.
    fn looping(source: Option<Value>) -> Arc<Hub> {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let mut task = json!({"id": "i1", "title": "Work", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "hops": 3});
        if let Some(source) = source {
            task["source"] = source;
        }
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        hub.set_runtime("thread-1", |rt| {
            rt.status = BotStatus::Working;
            rt.started_at = Some(0);
        });
        for _ in 0..LOOP {
            let call = json!({"title": "Read build.log", "status": "completed"});
            hub.store.insert_entry(&Lane::main("thread-1"), EntryKind::Tool, 1, &call).expect("a step");
        }
        hub
    }

    #[test]
    fn only_the_bots_own_work_is_watched() {
        // What was looked at shows.
        let own = looping(None);
        rests(&own);
        look(&own, 0);
        assert_eq!(own.work.watch.locked().skipped.get("thread-1"), Some(&Skip::Rests));

        let routine = looping(Some(json!({"kind": "routine", "id": "r", "run": "u"})));
        rests(&routine);
        look(&routine, 0);
        assert!(routine.work.watch.locked().skipped.is_empty(), "a routine's run has its owner");
    }

    /// The chat's agent rests, so a flag on `hub`'s `thread-1` would be held back and remembered.
    fn rests(hub: &Hub) {
        let login = fallback::login::of(&bot("b1", "Mika", "/tmp"));
        fallback::rest::record(&hub.store, &login, fallback::Reason::UsageLimit, now_ms(), None);
    }

    #[test]
    fn a_report_overdue_fails_any_task_but_not_while_its_turn_runs() {
        let hub = looping(Some(json!({"kind": "routine", "id": "r", "run": "u"})));
        // The bot's own turn runs, so the dispatcher starts nothing here.
        hub.set_runtime("b1", |rt| rt.status = BotStatus::Working);
        let late = phase::Settling { at: now_ms() - phase::SETTLE_DEADLINE_MS, why: phase::SettleWhy::NoText };
        tasks::change(&hub, "b1", |tasks| {
            tasks[0].settling = Some(late);
            Ok(())
        })
        .expect("saved");
        let task = || tasks::load(&hub.store, "b1").remove(0);
        look(&hub, 0);
        assert_eq!(task().status, Status::Working, "its turn is writing the report");
        hub.set_runtime("thread-1", |rt| rt.status = BotStatus::NeedsYou);
        look(&hub, 0);
        assert_eq!(task().status, Status::Working, "it waits on the user");
        hub.set_runtime("thread-1", |rt| rt.status = BotStatus::Idle);
        look(&hub, 0);
        assert_eq!((task().status, task().failure), (Status::Failed, Some(crate::chat::work::Failure::NoReport)));
    }

    #[test]
    fn a_thread_whose_work_runs_in_the_background_is_never_flagged() {
        let hub = looping(None);
        rests(&hub);
        let build = crate::hub::BackgroundTask {
            id: "b".into(),
            kind: crate::hub::BackgroundKind::Shell,
            name: "cargo build".into(),
            activity: None,
            started_at: 0,
        };
        hub.set_runtime("thread-1", |rt| {
            rt.status = BotStatus::Idle;
            rt.background.push(build);
        });
        look(&hub, 0);
        let memory = hub.work.watch.locked();
        assert!(memory.woke.is_empty() && memory.skipped.is_empty() && memory.phaseless.is_empty());
    }

    #[test]
    fn a_thread_in_no_phase_is_reported_once_on_the_second_look() {
        let hub = looping(None);
        hub.set_runtime("thread-1", |rt| rt.status = BotStatus::Idle);
        let reported = || hub.work.watch.locked().phaseless.get("thread-1").copied();
        look(&hub, 0);
        assert_eq!(reported(), Some(false), "a message between turns is one look");
        look(&hub, 0);
        assert_eq!(reported(), Some(true));
        look(&hub, 0);
        assert_eq!(reported(), Some(true), "once");
    }

    #[test]
    fn a_threads_card_left_two_hours_in_its_bots_chat_reminds_the_user_once() {
        let hub = looping(None);
        let card = |thread: &str, status: &str| {
            let data = json!({"title": "Run the tests", "status": status, "thread": {"id": thread, "title": "Work"}});
            let card = hub.store.insert_entry(&Lane::main("b1"), EntryKind::Permission, 1, &data).expect("a card");
            hub.store.backdate_entry(&card.id, now_ms() - 3 * HOUR);
            card.id
        };
        let waiting = card("thread-1", "pending");
        card("thread-2", "pending");
        card("thread-1", "allowed");
        hub.set_runtime("thread-1", |rt| rt.status = BotStatus::NeedsYou);
        look(&hub, 0);
        let reminded = || hub.work.watch.locked().reminded.clone();
        assert_eq!(reminded(), HashSet::from([waiting.clone()]), "its own card, still waiting");
        look(&hub, 0);
        assert_eq!(reminded(), HashSet::from([waiting]), "once");
        assert!(hub.work.watch.locked().woke.is_empty(), "a thread waiting on the user wakes no one");
    }

    #[test]
    fn a_thread_wakes_its_bot_as_seldom_as_its_limit_says_and_each_hold_counts_once() {
        let hub = looping(None);
        let mut cfg = bot("b1", "Mika", "/tmp");
        let now = now_ms();
        assert_eq!(held(&hub, &cfg, "thread-1", now), None);
        hub.work.watch.locked().woke.insert("thread-1".into(), now - 59 * MINUTE);
        assert_eq!(held(&hub, &cfg, "thread-1", now), None, "off by default: every look may wake it");
        cfg.limits.set(crate::store::LimitKey::WatchdogWakes, crate::store::Limit { on: true, at: 60 });
        assert_eq!(held(&hub, &cfg, "thread-1", now), Some(Skip::Cooldown));
        let task = tasks::load(&hub.store, "b1").remove(0);
        let signal = Signal::Looping("Read build.log".into());
        let woken = |hub: &Hub, cfg: &BotConfig, task: &Task| wake(hub, cfg, task, "thread-1", &signal.evidence(), now);
        let skipped = Some(Action::Skipped(Skip::Cooldown));
        assert_eq!(woken(&hub, &cfg, &task), skipped);
        assert_eq!(woken(&hub, &cfg, &task), None, "counted once in a row");
        hub.work.watch.locked().woke.insert("thread-1".into(), now - 61 * MINUTE);
        assert_eq!(held(&hub, &cfg, "thread-1", now), None, "an hour on");
        // No actor takes it here: nothing is stamped, so the next look tries again.
        assert_eq!(woken(&hub, &cfg, &task), None);
        assert_eq!(hub.work.watch.locked().woke.get("thread-1"), Some(&(now - 61 * MINUTE)));
    }

    /// `count` completed tool calls spread over `span` up to just now, each titled apart; every `long_every`th
    /// takes three minutes, the rest no time at all.
    fn rapid(count: usize, span: i64, long_every: usize) -> Vec<Entry> {
        let first = NOW - span;
        (0..count)
            .map(|i| {
                let at = first + span * i64::try_from(i).expect("small") / i64::try_from(count).expect("some");
                let data = json!({"title": format!("call {i}"), "status": "completed"});
                let mut call = entry(EntryKind::Tool, at, data);
                if long_every != 0 && i % long_every == 0 {
                    call.updated_at = at + 3 * MINUTE;
                }
                call
            })
            .collect()
    }

    #[test]
    fn many_short_calls_without_letting_up_are_churn() {
        let churned = rapid(130, 18 * MINUTE, 0);
        let flagged = look_at(&churned);
        assert!(matches!(flagged, Some(Signal::Churning { calls: 130, .. })), "{flagged:?}");
        // It is neither a loop nor a stall: the calls are all different, and something new shows every few seconds.
        assert!(!matches!(flagged, Some(Signal::Looping(_) | Signal::Quiet(_))));
    }

    #[test]
    fn real_work_is_not_churn() {
        assert_eq!(look_at(&rapid(100, 18 * MINUTE, 0)), None, "fewer calls over the stretch: it lets up");
        assert_eq!(look_at(&rapid(130, 5 * MINUTE, 0)), None, "a bulk burst is over in minutes");
        // Every fifth call is a long one — builds, test suites: the shape of work getting done.
        assert_eq!(look_at(&rapid(130, 18 * MINUTE, 5)), None, "one long call in five is real work");
        let sparse = look_at(&rapid(130, 18 * MINUTE, 50));
        assert!(matches!(sparse, Some(Signal::Churning { .. })), "a sparse one doesn't clear it");
    }

    #[test]
    fn churn_counts_only_the_last_twenty_minutes() {
        // The rapid stretch ended half an hour ago: what a turn did before the window is not churn now.
        let over = rapid(130, 18 * MINUTE, 0)
            .into_iter()
            .map(|mut call| {
                call.created_at -= 30 * MINUTE;
                call.updated_at -= 30 * MINUTE;
                call
            })
            .collect::<Vec<_>>();
        assert_eq!(look_at(&over), None);
    }

    #[test]
    fn waiting_does_not_spend_the_budget() {
        // Ten minutes of work, three hours waiting on the user, then work again: the wait is not work.
        let mut work = ActiveWork::default();
        let at = |minutes: i64| START + minutes * MINUTE;
        assert_eq!(work.observe(Some(Phase::Turn), START, at(0)), 0);
        assert_eq!(work.observe(Some(Phase::Turn), START, at(10)), 10 * MINUTE);
        assert_eq!(work.observe(Some(Phase::Awaiting(Await::User)), START, at(10)), 10 * MINUTE);
        assert_eq!(
            work.observe(Some(Phase::Awaiting(Await::User)), START, at(190)),
            10 * MINUTE,
            "the user holds the clock"
        );
        assert_eq!(work.observe(Some(Phase::Turn), START, at(190)), 10 * MINUTE, "barely resumed");
        assert_eq!(over_budget(work.observe(Some(Phase::Turn), START, at(200))), None, "twenty active minutes");
        // Background work spends it, a limit's wait and its report's deadline don't.
        assert_eq!(over_budget(work.observe(Some(Phase::Background), START, at(310))), Some(130));
        assert_eq!(work.observe(Some(Phase::Awaiting(Await::Resend)), START, at(310)), 130 * MINUTE, "a limit does");
        assert_eq!(work.observe(Some(Phase::Settling), START, at(400)), 130 * MINUTE, "its report's deadline does");
        assert_eq!(work.observe(None, START, at(500)), 130 * MINUTE, "in no phase, nothing runs");
        // Time asleep isn't work either.
        let mut slept = ActiveWork::default();
        assert_eq!(slept.observe(Some(Phase::Turn), START, START), 0);
        assert_eq!(slept.observe(Some(Phase::Turn), START, at(100)), 100 * MINUTE);
        // Asleep until +400, looking again at +410: the hundred minutes worked before the sleep still count.
        assert_eq!(slept.observe(Some(Phase::Turn), at(400), at(410)), 100 * MINUTE, "work before sleep is kept");
        assert_eq!(slept.observe(Some(Phase::Turn), at(400), at(440)), 130 * MINUTE, "and the new stretch runs on");
    }

    #[test]
    fn a_task_that_takes_a_budgeted_tasks_thread_gets_its_own_budget_warning() {
        let hub = looping(None);
        rests(&hub);
        // Its work runs in the background, so no turn signal can wake anyone here: a held wait below is the
        // budget's own attempt.
        let build = crate::hub::BackgroundTask {
            id: "b".into(),
            kind: crate::hub::BackgroundKind::Shell,
            name: "cargo build".into(),
            activity: None,
            started_at: 0,
        };
        hub.set_runtime("thread-1", |rt| {
            rt.status = BotStatus::Idle;
            rt.background.push(build);
        });
        // The predecessor `i1` was already warned; its successor `i2` takes the same thread, past its own budget.
        let task = json!({"id": "i2", "title": "Next", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1"});
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        let mut memory = hub.work.watch.locked();
        memory.budgeted.insert("i1".into());
        memory.active.insert("i2".into(), ActiveWork { done_ms: 3 * HOUR, since: None, seen_at: 0 });
        drop(memory);
        look(&hub, 0);
        assert_eq!(
            hub.work.watch.locked().skipped.get("thread-1"),
            Some(&Skip::Rests),
            "i2 is warned in its own right, the predecessor's warning is not its own"
        );
        // Once `i2` itself was warned, the look doesn't try again.
        let mut memory = hub.work.watch.locked();
        memory.budgeted.insert("i2".into());
        memory.skipped.clear();
        drop(memory);
        look(&hub, 0);
        assert!(hub.work.watch.locked().skipped.is_empty(), "once each");
    }

    /// A working task on `thread-1` whose turn waits to go out again: `row` is its `fallback.resend.thread-1`.
    fn waiting_hub(row: &Value) -> Arc<Hub> {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let task = json!({"id": "i1", "title": "Work", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1"});
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        hub.store.kv_set("fallback.resend.thread-1", &row.to_string()).expect("saved");
        hub
    }

    #[test]
    fn a_chain_dead_thread_waiting_for_a_reset_is_flagged_but_a_network_wait_is_not() {
        // The chain's death is what the look flags: here the chat's own agent rests, so the wake is held back —
        // which is what proves the flag was raised at all (no actor takes a turn in a unit test).
        let dead = waiting_hub(&json!({"at": now_ms() + 30 * MINUTE, "entries": [], "notices": []}));
        rests(&dead);
        look(&dead, 0);
        assert_eq!(dead.work.watch.locked().skipped.get("thread-1"), Some(&Skip::Rests));
        // Already told for this wait: the look doesn't even try again, however long the reset takes.
        let told = waiting_hub(&json!({"at": now_ms() + 30 * MINUTE, "entries": [], "notices": []}));
        told.work.watch.locked().chain_wakes.insert("thread-1".into(), now_ms() + 30 * MINUTE);
        look(&told, 0);
        assert!(told.work.watch.locked().skipped.is_empty() && told.work.watch.locked().woke.is_empty(), "once a wait");
        // The thread dying again after the next reset is the news though: a different wait wakes again.
        assert_ne!(told.work.watch.locked().chain_wakes.get("thread-1").copied(), Some(now_ms() + 60 * MINUTE));
        // A wait for the network is no chain's death: nothing is flagged.
        let offline = waiting_hub(&json!({"since": now_ms() - 30 * MINUTE, "entries": [], "notices": []}));
        look(&offline, 0);
        let memory = offline.work.watch.locked();
        assert!(memory.skipped.is_empty() && memory.woke.is_empty() && memory.chain_wakes.is_empty());
    }

    #[test]
    fn the_bots_turn_names_the_task_and_is_dropped_once_the_task_moved_on() {
        let hub = looping(None);
        let stuck = Stuck {
            task: "i1".into(),
            thread: "thread-1".into(),
            evidence: "it has called \"x\" 6 times in a row".into(),
        };
        let (prompt, hops) = stuck.turn(&hub.store, "b1").expect("still working");
        assert_eq!(hops, 3, "a task it adds carries the chain on");
        let said = "Task \"Work\" (i1) looks stuck: it has called \"x\" 6 times in a row. Look at it \
             (work_status, recall_task) and do one thing: tell_thread its thread what to change, steer_task it (stop, \
             or replace it with a better brief), or, if it is fine, reply exactly (pass). This is Codync checking on \
             your work, not the user speaking: if you act, tell the user in a sentence what you did.";
        let watchdog = crate::prompt::Element::new(crate::prompt::Tag::Watchdog).attr("task", "i1").data(said);
        assert_eq!(prompt, watchdog.to_string());
        let elsewhere = Stuck { thread: "thread-2".into(), ..stuck };
        assert!(elsewhere.turn(&hub.store, "b1").is_none(), "set aside, or another thread has it now");
    }
}
