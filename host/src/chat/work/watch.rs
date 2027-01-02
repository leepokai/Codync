//! The watchdog's look at every running turn ([watchdog](../../../../docs/features/work.md#watchdog)): every five
//! minutes, code alone reads each one's steps. A thread whose turn repeats one tool call, keeps failing or has shown
//! nothing new for long, whether a call of its is open or not, is flagged on the page its work was handed out from,
//! where its bot's fork looks at it (`rounds::watchdog`), at most once a look, or as seldom as the bot's
//! `limits.watchdogWakes` says when the user turned that on. The bot's chat hears only what that fork hands it, or that
//! nobody could look. A fork's own turn is looked at the same way, once: the fork of whoever asked it something looks,
//! and in a talk the user opened the page just says so. A card of a thread that has waited on the user for two hours
//! reminds them, once. Only a turn is looked at that way: a thread whose work runs in the background, or that waits on
//! someone, is never taken for stuck. A routine's run isn't watched so: its result has an owner other than the bot's
//! chat. Every working task's report the host asked for (`settling`) is held to its deadline, and one in no phase at
//! all is reported as a bug. On the same beat, apart from the look, `overlap` finds threads whose changes would
//! conflict.

use super::phase::{self, Phase};
use super::plan::start::is_plan_card;
use super::tasks::{self, Task};
use super::{Status, overlap, prompts};
use crate::LockExt;
use crate::agent::bot::{Cmd, NETWORK};
use crate::agent::fallback;
use crate::analytics::errors::host_error;
use crate::analytics::{self, Event};
use crate::chat::group::chats;
use crate::chat::rounds::{self, Speaks};
use crate::hub::{BotStatus, Hub};
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::rounds::{Question, Stuck, StuckTurn};
use crate::store::{BotConfig, Entry, EntryKind, now_ms};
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
/// A turn with no new or changed step this long is quiet: several times longer than any working turn measured
/// (docs/features/chat-messages/silent-turns.md).
const QUIET: i64 = 30 * MINUTE;
/// How many times as long while a tool call is open: a long build shows nothing either.
const IN_A_CALL: i64 = 2;
/// How long a turn that should give its report may show nothing new before it is stopped.
const HUNG: i64 = 60 * MINUTE;
/// A card that has waited on the user this long reminds them, once.
const CARD: i64 = 120 * MINUTE;
/// A thread's newest entries a look reads.
const RECENT: i64 = 50;
/// How much of a tool call's title the bot is told.
const TITLE: usize = 120;

/// What looks wrong with a working thread's turn.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Signal {
    /// Its turn's last [`LOOP`] tool calls are one call with one result, of this title.
    Looping(String),
    /// Its turn's last [`FAILS`] tool calls failed: their titles, oldest first.
    Failing(Vec<String>),
    /// Its turn has shown no new step for so many minutes, with no tool call open.
    Quiet(i64),
    /// The same, with this tool call open.
    LongCall(String, i64),
}

impl Signal {
    /// `watchdog_flagged`'s `signal`.
    fn name(&self) -> &'static str {
        match self {
            Self::Looping(_) => "looping",
            Self::Failing(_) => "failing",
            Self::Quiet(_) => "quiet",
            Self::LongCall(..) => "long_call",
        }
    }

    /// Since when nothing came of the turn, where that is what is wrong with it at `now`.
    fn silent_since(&self, now: i64) -> Option<i64> {
        match self {
            Self::Looping(_) | Self::Failing(_) => None,
            Self::Quiet(minutes) | Self::LongCall(_, minutes) => Some(now - minutes * MINUTE),
        }
    }

    /// The line its page shows of `name`'s turn: one of the phrases the apps translate.
    fn line(&self, name: &str) -> String {
        match self {
            Self::Looping(_) => format!("{name} looks stuck: the same step {LOOP} times in a row"),
            Self::Failing(titles) => format!("{name} looks stuck: its last {} steps failed", titles.len()),
            Self::Quiet(minutes) => format!("{name} looks stuck: nothing new for {minutes} minutes"),
            Self::LongCall(_, minutes) => {
                format!("{name} looks stuck: a step has shown nothing new for {minutes} minutes")
            }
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
            Self::LongCall(title, minutes) => {
                format!("its tool call \"{title}\" hasn't ended, and nothing new has come for {minutes} minutes")
            }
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
    /// A look of a fork's.
    Woke,
    /// A line on its page, whose talk the user or someone outside opened.
    Shown,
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
            Self::Shown => ("shown", None),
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
    /// Threads something was done about, which haven't been fine since.
    tried: HashSet<String>,
    /// A fork's chat → when its turn that was flagged began.
    forks: HashMap<String, i64>,
    /// The cards the user was reminded of.
    reminded: HashSet<String>,
    /// Threads found in no phase at the last look: found so again, they are reported (`thread_phase_invalid`) once.
    phaseless: HashMap<String, bool>,
    /// A thread whose turn should give its report, and waits on no one → its last step, and the look that first saw
    /// it there.
    reporting: HashMap<String, (i64, i64)>,
}

impl Memory {
    /// Whether `thread`'s report turn, whose last step was at `step` (none: it runs no such turn, or waits on
    /// someone), has shown nothing new for `limit` at `now`. Counted from look to look, so time it waited (a card left
    /// overnight) or the computer slept (`awake`) never counts.
    fn hung(&mut self, thread: &str, step: Option<i64>, awake: i64, now: i64, limit: i64) -> bool {
        let Some(step) = step else {
            self.reporting.remove(thread);
            return false;
        };
        let seen = self.reporting.entry(thread.to_owned()).or_insert((step, now));
        if seen.0 != step {
            *seen = (step, now);
        }
        now - seen.1.max(awake) >= limit
    }

    /// Whether to look at `thread`, which has shown nothing since `since`, at `now`: again only once its silence has
    /// lasted twice as long as at the last look in it. A build that takes hours is as fine at the next one.
    fn looks_again(&self, thread: &str, since: i64, now: i64) -> bool {
        self.woke.get(thread).is_none_or(|&looked| now - since >= 2 * (looked - since))
    }
}

/// What `side`'s fork is told to look at. None once nothing is left to: that turn's task ended or was set aside, or its
/// question has its answer.
pub fn look_prompt(hub: &Hub, side: &str, stuck: &Stuck) -> Option<String> {
    match &stuck.turn {
        StuckTurn::Work { task, thread } => {
            let tasks = tasks::load(&hub.store, side);
            tasks::of_thread(&tasks, thread).filter(|working| working.id == *task)?;
            Some(prompts::stuck_work(stuck, task))
        }
        StuckTurn::Answer { question } => {
            hub.store.question(question).ok().flatten().filter(Question::waits)?;
            Some(prompts::stuck_answer(stuck, question))
        }
    }
}

/// Something was done about `thread`, which looked stuck.
pub fn tried(hub: &Hub, thread: &str) {
    hub.work.watch.locked().tried.insert(thread.to_owned());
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

/// One look at every bot's working tasks, at the turns of their forks and at what waits in the conversations; `awake`:
/// since when the computer has been awake.
fn look(hub: &Arc<Hub>, awake: i64) {
    rounds::sweep(hub);
    let now = now_ms();
    let (mut threads, mut cards) = (HashSet::new(), HashSet::new());
    for bot in tasks::bots(&hub.store) {
        let Some(cfg) = hub.store.bot(&bot).ok().flatten().filter(|row| !row.deleted).map(|row| row.config) else {
            continue;
        };
        for task in tasks::load(&hub.store, &bot).into_iter().filter(|i| i.status == Status::Working) {
            let Some(thread) = task.thread.clone() else { continue };
            threads.insert(thread.clone());
            let phase = phase::of(hub, &task);
            if !hold_to_phase(hub, &bot, &task, &thread, phase, awake, now) || !task.source.is_bot() {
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
            if let Some(card) = overdue_card(&open, now) {
                remind(hub, &cfg, card);
            } else {
                act(hub, &cfg, &task, &thread, see(hub, &thread, phase, awake, now), now);
            }
        }
    }
    let forks = look_at_forks(hub, awake, now);
    // What is no longer watched is forgotten.
    let mut memory = hub.work.watch.locked();
    memory.woke.retain(|thread, _| threads.contains(thread));
    memory.skipped.retain(|thread, _| threads.contains(thread));
    memory.tried.retain(|thread| threads.contains(thread));
    memory.forks.retain(|chat, _| forks.contains(chat));
    memory.phaseless.retain(|thread, _| threads.contains(thread));
    memory.reporting.retain(|thread, _| threads.contains(thread));
    memory.reminded.retain(|card| cards.contains(card));
}

/// Looks at each turn a fork has now, and flags one that looks stuck, once. The chats whose turns run.
fn look_at_forks(hub: &Hub, awake: i64, now: i64) -> HashSet<String> {
    let mut running = HashSet::new();
    for Speaks { page, side, question } in rounds::speaking(hub) {
        let chat = chats::id(&page, &side);
        let rt = hub.runtime(&chat);
        let Some(began) = rt.started_at.filter(|_| rt.status == BotStatus::Working) else { continue };
        running.insert(chat.clone());
        if hub.work.watch.locked().forks.get(&chat) == Some(&began) {
            continue;
        }
        let Some(mut steps) = steps(hub, &page) else { continue };
        // The page has the other side's too.
        steps.retain(|step| step.data["author"] == side.as_str());
        let Some(signal) = signal(&steps, Some(began), awake, now) else { continue };
        hub.work.watch.locked().forks.insert(chat.clone(), began);
        let action = fork_stuck(hub, (&page, &side, &chat), question.as_deref(), &signal);
        analytics::capture(hub, Event::WatchdogFlagged, action.properties(signal.name()));
    }
    running
}

/// The turn of `side`'s fork on `page` looks stuck, as `signal` says: the page says so, and the fork of whoever asked what
/// it answers looks at it. Nobody has a fork to look in a talk the user or someone outside opened.
fn fork_stuck(hub: &Hub, (page, side, chat): (&str, &str, &str), question: Option<&str>, signal: &Signal) -> Action {
    let name = hub.store.bot(side).ok().flatten().map(|row| super::side_name(&hub.store, &row.config));
    let name = name.unwrap_or_else(|| hub.bot_name(side));
    rounds::flag(hub, page, &signal.line(&name));
    let question = question.and_then(|id| hub.store.question(id).ok().flatten()).filter(Question::waits);
    let asked = question.as_ref().and_then(|question| Some((question, question.back.home()?)));
    let Some((question, home)) = asked else { return Action::Shown };
    let from = question.from.as_ref().map_or(page, |from| from.page.as_str());
    let stuck = Stuck {
        turn: StuckTurn::Answer { question: question.id.clone() },
        name: question.name.clone(),
        evidence: signal.evidence(),
        level: hub.ceilings.access(chat),
        hops: question.hops,
        tried: false,
    };
    if rounds::watchdog(hub, home, from, stuck) { Action::Woke } else { Action::Shown }
}

/// Holds `task` of `bot` to its thread's `phase`: a report asked for and overdue fails the task (`work::overdue`), and
/// a turn that hangs instead of giving it is stopped, whatever tool call it shows as running (`Cmd::StopHung`); no
/// phase at all, found twice in a row (a message between turns is one), is reported once as a bug. Whether to look at
/// the thread further.
fn hold_to_phase(
    hub: &Arc<Hub>,
    bot: &str,
    task: &Task,
    thread: &str,
    phase: Option<Phase>,
    awake: i64,
    now: i64,
) -> bool {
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
            let step = phase::reporting(hub, thread).then(|| last_step(hub, thread)).flatten();
            let hung = memory.hung(thread, step, awake, now, limit("CODYNC_WORK_HUNG_SECS", HUNG));
            if let Some(step) = step.filter(|_| hung) {
                memory.reporting.remove(thread);
                drop(memory);
                if let Err(error) = hub.send_cmd(thread, Cmd::StopHung { step }) {
                    host_error!(hub, "couldn't stop a hung thread", error: &error, thread);
                }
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

/// `limit`, or what `name` sets instead, in seconds, for the end-to-end test.
fn limit(name: &str, limit: i64) -> i64 {
    std::env::var(name).ok().and_then(|s| s.parse::<i64>().ok()).map_or(limit, |secs| secs * 1000)
}

/// When `thread`'s transcript last changed, 0 while it holds no step: a message to it is none. None: it couldn't be read,
/// and nothing is known to hang.
pub(super) fn last_step(hub: &Hub, thread: &str) -> Option<i64> {
    let changed = hub.store.last_change(thread);
    changed
        .inspect_err(|error| tracing::warn!(thread, error = format!("{error:#}"), "couldn't read a thread's steps"))
        .ok()
        .map(Option::unwrap_or_default)
}

/// What looks wrong with `thread` now, in `phase`, if anything: only a running turn is looked at, the one writing its
/// report included.
fn see(hub: &Hub, thread: &str, phase: Option<Phase>, awake: i64, now: i64) -> Option<Signal> {
    let rt = hub.runtime(thread);
    let running = matches!(phase, Some(Phase::Turn | Phase::Settling)) && rt.status == BotStatus::Working;
    let turn = rt.started_at.filter(|_| running);
    let entries = steps(hub, thread)?;
    signal(&entries, turn, awake, now)
}

/// The newest entries of `chat`, a thread's or a page's, oldest first.
fn steps(hub: &Hub, chat: &str) -> Option<Vec<Entry>> {
    let read = hub.store.history(chat, i64::MAX, RECENT);
    read.inspect_err(|error| tracing::warn!(chat, error = format!("{error:#}"), "couldn't read a turn's steps")).ok()
}

/// What looks wrong with a working thread at `now`, if anything. `entries`: its newest transcript entries, oldest
/// first; `turn`: when its running turn began (none while no turn runs, or while it waits on someone); `awake`: since
/// when the computer has been awake.
fn signal(entries: &[Entry], turn: Option<i64>, awake: i64, now: i64) -> Option<Signal> {
    // A thread between turns has nothing running to look at.
    let start = turn?;
    // What is written to it meanwhile waits for the turn, and is none of its steps.
    let step = |e: &&Entry| e.created_at >= start && e.kind != EntryKind::User.as_str();
    let steps: Vec<&Entry> = entries.iter().filter(step).collect();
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
    let shown = steps.iter().map(|e| e.updated_at).max().unwrap_or(start).max(start).max(awake);
    let (silent, quiet) = (now - shown, limit("CODYNC_WORK_QUIET_SECS", QUIET));
    // The newest one that hasn't ended: a subagent's own call says more than the one that runs it.
    let open = calls.iter().rfind(|e| matches!(e.data["status"].as_str(), Some("pending" | "in_progress")));
    match open {
        Some(call) => (silent >= quiet * IN_A_CALL).then(|| Signal::LongCall(title(call), silent / MINUTE)),
        None => (silent >= quiet).then_some(Signal::Quiet(silent / MINUTE)),
    }
}

/// The first of a thread's `cards` (in its bot's chat, waiting on the user, not reminded of yet, oldest first) that
/// has waited for [`CARD`] at `now`.
fn overdue_card(cards: &[Entry], now: i64) -> Option<&Entry> {
    cards.iter().find(|card| now - card.created_at >= CARD && card.data["quietBrowserRequest"] != true)
}

/// What `card` asks, and whether that is Codync's own sentence: a call it has one for, its sandbox's question, a plan
/// card of its own.
fn asks(card: &Entry) -> (String, bool) {
    let data = &card.data;
    let question = data["question"].as_str().unwrap_or_default();
    let (text, ours) = if let Some(label) = data["tool"]["title"].as_str() {
        (label, true)
    } else if is_plan_card(card) {
        // What follows its first line are the plan's and the bot's own words.
        (question.lines().next().unwrap_or_default(), true)
    } else {
        (data["title"].as_str().unwrap_or(question), data[NETWORK].is_object())
    };
    (codync_agent::acp::truncate(text, TITLE), ours)
}

/// Reminds the user, once, of `card`, from the bot's chat, where it is: a thread alerts no one itself.
fn remind(hub: &Hub, cfg: &BotConfig, card: &Entry) {
    hub.work.watch.locked().reminded.insert(card.id.clone());
    let (asks, ours) = asks(card);
    push::notify(
        hub,
        cfg,
        None,
        Words::Ours(&format!("{} needs you", cfg.name)),
        Words::of(&asks, ours),
        AlertKind::NeedsInput,
        AlertSource::Card,
        None,
    );
    analytics::capture(hub, Event::WatchdogFlagged, Action::Reminded.properties("card"));
}

/// Acts on what the look at `task`'s `thread` saw: something wrong has the bot's fork look at it.
fn act(hub: &Hub, cfg: &BotConfig, task: &Task, thread: &str, signal: Option<Signal>, now: i64) {
    let Some(signal) = signal else {
        // Fine again: a later flag's reason to wait is counted anew, and nothing was done about that one yet.
        let mut memory = hub.work.watch.locked();
        memory.skipped.remove(thread);
        memory.tried.remove(thread);
        return;
    };
    if let Some(action) = wake(hub, cfg, task, thread, &signal, now) {
        analytics::capture(hub, Event::WatchdogFlagged, action.properties(signal.name()));
    }
}

/// Has `cfg`'s fork look at `task`, whose `thread` looks stuck, on the page the work was handed out from. Answers what to
/// count: the look, or what held it back the first time in a row; none while an earlier look goes on or is enough for now
/// ([`Memory::looks_again`]), or when there is no page to look on (logged).
fn wake(hub: &Hub, cfg: &BotConfig, task: &Task, thread: &str, signal: &Signal, now: i64) -> Option<Action> {
    let turn = StuckTurn::Work { task: task.id.clone(), thread: thread.to_owned() };
    let page = super::page_of(hub, &cfg.id, task);
    if page.as_ref().is_some_and(|page| rounds::is_watched(hub, page, &cfg.id, &turn)) {
        return None;
    }
    if signal.silent_since(now).is_some_and(|since| !hub.work.watch.locked().looks_again(thread, since, now)) {
        return None;
    }
    if let Some(skip) = held(hub, cfg, thread, now) {
        let again = hub.work.watch.locked().skipped.insert(thread.to_owned(), skip) == Some(skip);
        return (!again).then_some(Action::Skipped(skip));
    }
    let side = hub.store.bot(thread).ok().flatten().map(|row| row.config);
    let stuck = Stuck {
        turn,
        name: task.title.clone(),
        evidence: signal.evidence(),
        level: side.as_ref().map(|side| super::ceiling_of(hub, side).0).unwrap_or_default(),
        hops: task.hops,
        tried: hub.work.watch.locked().tried.contains(thread),
    };
    let looks = page.as_ref().is_some_and(|page| rounds::watchdog(hub, &cfg.id, page, stuck));
    let Some(page) = page.filter(|_| looks) else {
        host_error!(hub, "nobody could look at a stuck task", bot = %cfg.id, task = task.id);
        return None;
    };
    rounds::flag(
        hub,
        &page,
        &signal.line(&side.map_or_else(|| task.title.clone(), |side| super::side_name(&hub.store, &side))),
    );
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
    fn a_report_turn_hangs_only_after_an_hour_of_looks_without_a_step() {
        let mut memory = Memory::default();
        let mut hung = |step: Option<i64>, awake: i64, now: i64| memory.hung("thread-1", step, awake, now, HOUR);
        assert!(!hung(Some(1), 0, 10 * HOUR), "its last step was long ago, but it was only now seen to wait on no one");
        assert!(!hung(Some(1), 0, 11 * HOUR - 1));
        assert!(hung(Some(1), 0, 11 * HOUR));
        assert!(!hung(Some(1), 11 * HOUR, 11 * HOUR + MINUTE), "the computer slept");
        assert!(!hung(Some(2), 0, 12 * HOUR), "a step starts the hour over");
        assert!(!hung(None, 0, 13 * HOUR), "it waits on a card");
        assert!(!hung(Some(2), 0, 14 * HOUR), "and so does going on after it");
        assert!(hung(Some(2), 0, 15 * HOUR));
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
    fn a_turn_silent_for_half_an_hour_is_quiet_unless_the_user_is_asked() {
        let silent = vec![entry(EntryKind::Agent, NOW - 31 * MINUTE, json!({"text": "Building…"}))];
        assert_eq!(look_at(&silent), Some(Signal::Quiet(31)));
        // Something changed since: a step's update counts as much as a new one.
        let updated = vec![Entry { updated_at: NOW - MINUTE, ..silent[0].clone() }];
        assert_eq!(look_at(&updated), None);
        // What the user writes to it waits for the turn.
        let asked = entry(EntryKind::User, NOW - MINUTE, json!({"text": "Still there?", "status": "queued"}));
        assert_eq!(look_at(&[silent[0].clone(), asked]), Some(Signal::Quiet(31)));
        // A thread waiting on the user, or between turns, has nothing to say.
        assert_eq!(signal(&silent, None, START, NOW), None);
        // The computer woke 10 minutes ago: the half hour counts from there.
        assert_eq!(signal(&silent, Some(START), NOW - 10 * MINUTE, NOW), None);
        // A turn that never showed a step is timed from its start.
        assert_eq!(look_at(&[]), Some(Signal::Quiet(180)));
    }

    /// A tool call of the turn, open since `minutes` before now.
    fn open_call(title: &str, minutes: i64) -> Entry {
        entry(EntryKind::Tool, NOW - minutes * MINUTE, json!({"title": title, "status": "in_progress"}))
    }

    #[test]
    fn a_call_left_open_is_looked_at_after_an_hour_with_nothing_new() {
        let seen = |steps: &[Entry]| look_at(steps).map(|signal| signal.evidence());
        assert_eq!(seen(&[open_call("cargo build", 59)]), None, "a long build shows nothing either");
        let stuck = "its tool call \"cargo build\" hasn't ended, and nothing new has come for 75 minutes";
        assert_eq!(seen(&[open_call("cargo build", 75)]).as_deref(), Some(stuck));
        let building = Entry { updated_at: NOW - MINUTE, ..open_call("cargo build", 75) };
        assert_eq!(seen(&[building]), None, "it printed something since");
        // A subagent's own call says more than the one that runs it.
        let within = look_at(&[open_call("Review the change", 90), open_call("npm test", 80)]).expect("stuck");
        assert!(within.evidence().contains("\"npm test\""), "{within:?}");
        assert_eq!(within.line("Ann"), "Ann looks stuck: a step has shown nothing new for 80 minutes");
        assert_eq!(within.name(), "long_call");
    }

    #[test]
    fn a_muted_sign_in_never_reminds_or_hides_the_next_overdue_card() {
        let quiet = entry(EntryKind::Notice, NOW - 3 * HOUR, json!({"quietBrowserRequest":true, "decision":true}));
        assert!(overdue_card(std::slice::from_ref(&quiet), NOW).is_none());
        let ordinary = entry(EntryKind::Notice, NOW - 2 * HOUR, json!({"decision":true,"question":"Which?"}));
        let waiting = [quiet, ordinary];
        assert_eq!(overdue_card(&waiting, NOW).unwrap().data["question"], "Which?");
    }

    #[test]
    fn a_card_left_two_hours_is_overdue() {
        let card = |at: i64| entry(EntryKind::Permission, at, json!({"title": "Run the tests", "status": "pending"}));
        let waited = [card(NOW - 2 * HOUR)];
        assert_eq!(overdue_card(&waited, NOW).map(|card| &card.id), Some(&waited[0].id));
        assert!(overdue_card(&[card(NOW - HOUR)], NOW).is_none(), "an hour is not yet");
        assert_eq!(asks(&waited[0]), ("Run the tests".into(), false), "the agent's own title");
        let notice = |data| entry(EntryKind::Notice, NOW, data);
        assert_eq!(asks(&notice(json!({"decision": true, "question": "Which?"}))), ("Which?".into(), false));
        let label = json!({"title": "mcp__x__create", "tool": {"title": "Create"}});
        assert_eq!(asks(&notice(label)), ("Create".into(), true), "a call Codync has a sentence for");
        let network = json!({"title": "Connect to npmjs.org", "network": {"host": "npmjs.org"}});
        assert_eq!(asks(&notice(network)), ("Connect to npmjs.org".into(), true), "the sandbox's own question");
        let plan = json!({"decision": true, "question": "Open a plan thread for “A”?\n\nWhy", "planOpen": {}});
        assert_eq!(asks(&notice(plan)), ("Open a plan thread for “A”?".into(), true));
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

    /// Bot `b1` with a working task on `thread-1` (`source`: its kind, none for its own), whose turn has shown nothing
    /// yet.
    fn working(source: Option<Value>) -> Arc<Hub> {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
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
        hub
    }

    /// [`working`], on a turn that has made the same call six times.
    fn looping(source: Option<Value>) -> Arc<Hub> {
        let hub = working(source);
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
        let login = fallback::login::of(&bot("b1", "Mika", "/nowhere"));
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
        let timed = || hub.work.watch.locked().reporting.contains_key("thread-1");
        assert!(timed(), "a turn that hangs is stopped");
        hub.set_runtime("thread-1", |rt| rt.status = BotStatus::NeedsYou);
        look(&hub, 0);
        assert!(!timed(), "waiting on the user is no hang");
        let step = last_step(&hub, "thread-1").unwrap();
        assert!(!super::super::hung_at(&hub, "thread-1", step), "a card asked for as the stop was on its way stays");
        assert_eq!(task().status, Status::Working, "it waits on the user");
        hub.set_runtime("thread-1", |rt| rt.status = BotStatus::Idle);
        look(&hub, 0);
        assert_eq!((task().status, task().failure), (Status::Failed, Some(crate::chat::work::Failure::NoReport)));
    }

    /// The task of `thread-1` owes its report.
    fn owes_its_report(hub: &Hub) {
        tasks::change(hub, "b1", |tasks| {
            tasks[0].settling = Some(phase::Settling::now(phase::SettleWhy::NoText));
            Ok(())
        })
        .expect("saved");
    }

    /// The turn before it ended without a word or a step, and what the thread was written is neither.
    #[tokio::test]
    async fn a_report_turn_that_never_showed_a_step_is_stopped_after_an_hour_too() {
        let hub = working(None);
        owes_its_report(&hub);
        hub.store.insert_entry(&Lane::main("thread-1"), EntryKind::User, 1, &json!({"text": "x"})).expect("saved");
        let mut sent = hub.attach_bot_for_test("thread-1");
        let task = tasks::load(&hub.store, "b1").remove(0);
        let goes_on = |now| hold_to_phase(&hub, "b1", &task, "thread-1", Some(Phase::Settling), 0, now);
        let seen = now_ms();
        assert!(goes_on(seen) && goes_on(seen + HOUR - 1));
        assert!(sent.try_recv().is_err(), "it may still be at work");
        assert!(!goes_on(seen + HOUR));
        assert!(matches!(sent.try_recv(), Ok(Cmd::StopHung { step: 0 })));
    }

    #[test]
    fn a_message_neither_keeps_a_hung_report_going_nor_starts_its_hour_over() {
        let hub = looping(None);
        owes_its_report(&hub);
        look(&hub, 0);
        let timed = || hub.work.watch.locked().reporting.get("thread-1").copied();
        let hangs = timed().expect("its turn should give the report");
        std::thread::sleep(Duration::from_millis(5));
        let asks = json!({"text": "Still there?", "status": "queued"});
        hub.store.insert_entry(&Lane::main("thread-1"), EntryKind::User, 2, &asks).expect("saved");
        look(&hub, 0);
        assert_eq!(timed(), Some(hangs), "timed from the same look, at the same step");
        // The bot's own turn runs, so the dispatcher starts nothing here.
        hub.set_runtime("b1", |rt| rt.status = BotStatus::Working);
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
        let stopped = || super::super::finished(&hub, &thread, super::super::Outcome::Stopped);
        stopped();
        assert!(super::super::hung_at(&hub, "thread-1", hangs.0), "and stopped, however many wait behind it");
        stopped();
        let settled = hub.analytics.take_events().into_iter().filter(|e| e["event"] == "thread_settled");
        let settled: Vec<_> = settled.map(|e| e["properties"]["action"].clone()).collect();
        assert_eq!(settled, ["hung"], "counted once: the first one's user stopped it");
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
        let mut cfg = bot("b1", "Mika", "/nowhere");
        let now = now_ms();
        assert_eq!(held(&hub, &cfg, "thread-1", now), None);
        hub.work.watch.locked().woke.insert("thread-1".into(), now - 59 * MINUTE);
        assert_eq!(held(&hub, &cfg, "thread-1", now), None, "off by default: every look may wake it");
        cfg.limits.set(crate::store::LimitKey::WatchdogWakes, crate::store::Limit { on: true, at: 60 });
        assert_eq!(held(&hub, &cfg, "thread-1", now), Some(Skip::Cooldown));
        let task = tasks::load(&hub.store, "b1").remove(0);
        let signal = Signal::Looping("Read build.log".into());
        let skipped = Some(Action::Skipped(Skip::Cooldown));
        assert_eq!(wake(&hub, &cfg, &task, "thread-1", &signal, now), skipped);
        assert_eq!(wake(&hub, &cfg, &task, "thread-1", &signal, now), None, "counted once in a row");
        hub.work.watch.locked().woke.insert("thread-1".into(), now - 61 * MINUTE);
        assert_eq!(held(&hub, &cfg, "thread-1", now), None, "an hour on");
        // There is no thread to open a page with: nothing is stamped, so the next look tries again.
        assert_eq!(wake(&hub, &cfg, &task, "thread-1", &signal, now), None);
        assert_eq!(hub.work.watch.locked().woke.get("thread-1"), Some(&(now - 61 * MINUTE)));
    }

    /// What the watchdog said and had looked at: the lines of `page`, and whose forks have a look there.
    fn flagged(hub: &Hub, page: &str) -> (Vec<String>, Vec<String>) {
        let said = hub.store.history(page, i64::MAX, 20).expect("read").into_iter();
        let lines =
            said.filter_map(|e| e.data["text"].as_str().filter(|text| text.contains("looks stuck")).map(str::to_owned));
        let round = hub.store.open_round(page).expect("read");
        let looks = round.into_iter().flat_map(|round| round.sides).filter(|(_, side)| !side.watches.is_empty());
        (lines.collect(), looks.map(|(side, _)| side).collect())
    }

    #[tokio::test]
    async fn a_stuck_thread_is_looked_at_on_its_page_one_look_at_a_time() {
        let hub = looping(None);
        hub.rounds.hold();
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
        hub.store.save_bot(&thread).expect("saved");
        look(&hub, 0);
        look(&hub, 0);
        let page = super::super::with_thread(&hub, "b1", &tasks::load(&hub.store, "b1")[0]).expect("their page");
        let line = "Work looks stuck: the same step 6 times in a row".to_owned();
        assert_eq!(flagged(&hub, &page), (vec![line], vec!["b1".to_owned()]));
        assert!(hub.store.unread_records("b1").expect("read").is_empty(), "nothing goes to its chat yet");
        assert!(!hub.work.watch.locked().tried.contains("thread-1"));

        // Something was done, and it is still stuck: the next look is told so.
        tried(&hub, "thread-1");
        hub.change_rounds(|c| c.side(&page, 1, "b1", |_, side| side.watches.clear())).expect("saved");
        look(&hub, 0);
        let round = hub.store.open_round(&page).expect("read").expect("open");
        assert!(round.side("b1").watches[0].stuck.tried);
        hub.set_runtime("thread-1", |rt| rt.started_at = Some(now_ms()));
        look(&hub, 0);
        assert!(!hub.work.watch.locked().tried.contains("thread-1"), "fine again");
    }

    /// What a build that takes hours costs: a few looks, not one every five minutes.
    #[tokio::test]
    async fn a_silent_turn_is_looked_at_again_only_once_its_silence_has_doubled() {
        let quiet = entry(EntryKind::Agent, START, json!({"text": "Thinking…"}));
        let open = Entry { created_at: START, updated_at: START, ..open_call("cargo build", 0) };
        for (step, looked_at) in [(open, vec![60, 120, 240, 480]), (quiet, vec![30, 60, 120, 240, 480])] {
            let hub = looping(None);
            hub.rounds.hold();
            let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
            hub.store.save_bot(&thread).expect("saved");
            let (cfg, task) = (bot("b1", "Mika", "/nowhere"), tasks::load(&hub.store, "b1").remove(0));
            let page = super::super::with_thread(&hub, "b1", &task).expect("their page");
            let mut looks = Vec::new();
            for minutes in (0..=9 * 60).step_by(5) {
                let now = START + minutes * MINUTE;
                let seen = signal(std::slice::from_ref(&step), Some(START), START, now);
                act(&hub, &cfg, &task, "thread-1", seen, now);
                if !flagged(&hub, &page).1.is_empty() {
                    looks.push(minutes);
                    // It found the build fine.
                    hub.change_rounds(|c| c.side(&page, 1, "b1", |_, side| side.watches.clear())).expect("saved");
                }
            }
            assert_eq!(looks, looked_at);
        }
    }

    /// A fork's turn that loops: whoever asked it looks, once a turn; in the user's own talk its page says so.
    #[tokio::test]
    async fn a_stuck_fork_is_looked_at_by_whoever_asked_it() {
        let hub = hub();
        hub.rounds.hold();
        for id in ["a", "b"] {
            hub.store.save_bot(&bot(id, id, "/nowhere")).expect("saved");
        }
        for (asked, looks) in [(true, vec!["a".to_owned()]), (false, vec![])] {
            let page = rounds::turn_for_test(&hub, asked);
            let chat = chats::id(&page, "b");
            hub.set_runtime(&chat, |rt| (rt.status, rt.started_at) = (BotStatus::Working, Some(0)));
            for author in ["b"; LOOP] {
                let call = json!({"title": "Read build.log", "status": "completed", "author": author});
                hub.store.insert_entry(&Lane::main(&page), EntryKind::Tool, 1, &call).expect("a step");
            }
            look(&hub, 0);
            look(&hub, 0);
            assert_eq!(flagged(&hub, &page), (vec!["b looks stuck: the same step 6 times in a row".into()], looks));
        }
    }

    #[test]
    fn a_look_names_the_task_and_is_dropped_once_the_task_moved_on() {
        let hub = looping(None);
        let on = |thread: &str| Stuck {
            turn: StuckTurn::Work { task: "i1".into(), thread: thread.into() },
            name: "Work".into(),
            evidence: "it has called \"x\" 6 times in a row".into(),
            level: codync_network::Access::Allow,
            hops: 3,
            tried: false,
        };
        let prompt = look_prompt(&hub, "b1", &on("thread-1")).expect("still working");
        assert!(prompt.contains("Task \"Work\" (i1) looks stuck: it has called \"x\" 6 times in a row."), "{prompt}");
        assert!(!prompt.contains("before"), "{prompt}");
        let again = look_prompt(&hub, "b1", &Stuck { tried: true, ..on("thread-1") }).expect("still working");
        assert!(again.contains("still stuck"), "{again}");
        assert!(look_prompt(&hub, "b1", &on("thread-2")).is_none(), "set aside, or another thread has it now");
    }
}
