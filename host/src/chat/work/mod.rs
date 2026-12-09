//! Work a bot does away from its chat, so the chat keeps answering
//! ([the box](../../../../docs/plans/event-box.md), [threads](../../../../docs/features/work.md)).
//!
//! What the bot should work on is a **task** in its box ([`tasks`]). A **thread** works tasks, one at a time: a
//! **thread bot**, a `bots` row of its own (`BotConfig::thread_of`) copied from its bot, with its own actor, agent
//! process, session and transcript, because everything a running turn touches is keyed by bot id. Its memory is its
//! bot's (`BotConfig::as_owner`). It starts in a new session of its own with its task's message, never told the chat;
//! its instructions depend on where the task came from (`chat::context::render`). [`dispatch`] gives waiting tasks to
//! threads, up to the bot's `maxThreads`; a thread's last message of a turn is its task's result and goes back as a turn
//! in the bot's chat (`Cmd::TaskReport`). A routine run and another bot's request are tasks too ([`sources`]): their
//! result goes to the chat as the routine's message, or to the asking bot as its reply. No client lists a thread bot:
//! they see `work` on the bot and fetch a thread's transcript by id.
//!
//! Here: a thread's life from its turn's end to its report. [`steer`] has what the user and the bot do to a task,
//! [`tools`] the bot's tools ([`tell`] the one that passes words on to a thread, [`recall`] the one that looks back,
//! [`ask_chat`] a thread's question to its bot), [`reply`] the answer a thread owes its bot's question (`tell_thread`'s
//! `reply`), [`prompts`] the words, [`worktree`] the git worktree of a thread that works beside another in one
//! repository ([`fill`] what a new one is given), [`plain`] threads without a bot, [`watch`] the watchdog that wakes
//! the bot for a thread that looks stuck, [`archive`] the threads that ended over a week ago.

pub mod archive;
pub mod ask_chat;
pub mod context_use;
mod dispatch;
pub mod external;
mod fill;
mod leftovers;
mod phase;
pub mod plain;
pub mod plan;
pub mod plan_ring;
mod prompts;
pub mod pull;
mod recall;
mod rename;
pub mod reply;
mod seen;
mod sources;
mod steer;
mod sweep;
mod tasks;
mod tell;
mod thread;
mod thread_model;
mod tools;
mod watch;
mod worktree;

pub use dispatch::{Wait, as_side, dispatch};
pub use prompts::Writer;
pub use prompts::{BRIEF, EACH_TURN, asked, in_thread, relayed, report_notice, report_prompt};
pub use rename::rename;
pub use seen::{card_alert_target, mark_seen, user_started};
pub use sources::{access_of, add_request, add_routine, add_thread, routines_changed, source_of};
pub use steer::{Steer, cut_in, drop_task, first, retry, start_anyway, stop};
#[cfg(test)]
pub use tasks::put_working_for_test;
pub use tasks::{
    Approval, FromGroup, Kind, Model, Origin, Setup, Source, Status, doing, lines, outside, reporting, waiting_threads,
    wire, working_threads,
};
pub use tasks::{task_title, thread_of_task, thread_works};
pub use tell::{Passed, tell_choice};
pub use thread::{
    Refused as ThreadRefused, heard, message, picked_up, rest, thread as thread_of, unhear, wake, went_on, written,
};
pub use thread_model::{Agent as ThreadAgent, Pick as ThreadPick, set_model as set_thread_model, switch_back};
pub use tools::{TOOLS, acting_as, call, chat_owner, refuse_chat_only, thread_may, tools};
pub use watch::Stuck;
pub use worktree::{Worktree, enter as enter_worktree, in_repo, is_worktree};

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::analytics::errors::host_error;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, Store, now_ms};
use anyhow::{Result, anyhow};
pub use phase::SettleWhy;
use phase::Settling;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tasks::Task;

/// An ended task stays in its box this long, then goes to the [`archive`] with its thread, kept until the user's
/// `threadKeepDays`; `recall_task` still reads it for [`tasks::PAST_MS`].
const KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_TITLE: usize = 80;
const MAX_BRIEF: usize = 32_000;
/// How much of a thread's last message its task's report carries.
const MAX_REPORT: usize = 8_000;
/// A report shorter than this many characters may only point back to what the round said before ([`with_progress`]).
const POINTER_MAX: usize = 200;
/// Why a task that a host restart cut off, and that can't pick up, didn't finish.
pub const CUT_OFF: &str = "the computer's Codync restarted while it worked";
/// Why a task whose thread's turn never began didn't finish; the error follows.
const NOT_STARTED: &str = "it could not start: ";
/// How long a stopped turn gets to report back before its task is closed anyway. A little wider than the actor's
/// `CANCEL_GRACE`, so a turn ending at the grace boundary is still waited for; never a lock without an end.
const STOP_CLOSE_TIMEOUT: Duration = Duration::from_secs(20);

/// How many extra twenty-second waits a stop gets when a continued turn still uses the worktree. Bounded so a
/// stream of messages can't hold a checkout forever: after these, the actor is stopped before cleanup.
const STOP_CLOSE_RETRIES: u32 = 2;

/// Once the stop retries run out, how long cleanup waits for the actor to leave its worktree before it proceeds
/// anyway. Bounded so an actor that ignores `Cmd::Shutdown` cannot pin a checkout forever.
const ACTOR_EXIT_TIMEOUT: Duration = Duration::from_secs(5);

fn actor_exit_timeout(hub: &Hub) -> Duration {
    #[cfg(test)]
    {
        hub.work.actor_exit_timeout.locked().unwrap_or(ACTOR_EXIT_TIMEOUT)
    }
    #[cfg(not(test))]
    let _ = hub;
    #[cfg(not(test))]
    ACTOR_EXIT_TIMEOUT
}

/// What a task came to, for its bot.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    // `item`: reads a report stored before this release.
    #[serde(alias = "item")]
    pub task: String,
    pub title: String,
    /// Its thread's last message; `Err` holds why it didn't finish.
    pub outcome: Result<String, String>,
    pub hops: u8,
    /// The git worktree it worked in, if it had one of its own: where its changes are.
    #[serde(default)]
    pub worktree: Option<Worktree>,
    /// What the user wrote to its thread since its last report, word for word: not the thread's words.
    #[serde(default)]
    pub told: Vec<String>,
}

/// How a thread's turn ended (from its actor).
pub enum Outcome {
    Done(Option<String>),
    /// It ended normally while work it left runs in the background: work its agent reports
    /// (`agent::bot::background_tasks`), or something it runs detached (`agent::bot::background_work`). Its task waits
    /// on it, as often as that happens ([`phase::Phase::Background`]); `text`: its last message, a progress line.
    Waiting {
        text: Option<String>,
    },
    /// Why, in words for its bot.
    Failed(Failure, String),
    /// The host couldn't give the task to its thread, so no agent was ever asked; why, in words for its bot.
    Undispatched(String),
    Stopped,
}

/// A turn's session setup ran into its time limit (a routine run's or a workflow step's).
#[derive(Debug)]
pub struct SetupTimedOut;

impl std::fmt::Display for SetupTimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("session setup ran past its time limit")
    }
}

impl std::error::Error for SetupTimedOut {}

impl Outcome {
    /// Its thread's turn never began, for `error`.
    pub fn not_started(error: &anyhow::Error) -> Self {
        Self::Failed(Failure::Start, format!("{NOT_STARTED}{error:#}"))
    }

    /// A routine run went past its time limit.
    pub fn timed_out() -> Self {
        Self::Failed(Failure::TimedOut, crate::routines::TIMED_OUT.into())
    }

    /// Its thread's turn couldn't start, for `error`: setup cut off by the time limit ([`SetupTimedOut`]) ends it as
    /// timed out, as the box's own timer (`sources::watch`) does, so the run ends the same whichever fires first.
    pub fn start_failed(error: &anyhow::Error) -> Self {
        if error.is::<SetupTimedOut>() { Self::timed_out() } else { Self::not_started(error) }
    }

    /// The host couldn't give the task to its thread, for `error`: to the user, it could not start either.
    fn not_dispatched(error: &anyhow::Error) -> Self {
        Self::Undispatched(format!("{NOT_STARTED}{error:#}"))
    }
}

/// What kept a task from finishing: `work_finished`'s `error`. Saved with its task, and a host from before a new
/// one reads a box that names it as empty (`tasks::load`): what only `work_finished` tells apart stays out of
/// here, as `dispatch` does ([`Outcome::Undispatched`]).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// Its thread's turn never began (the agent didn't start, needs sign-in, opened no session).
    Start,
    /// Its thread's agent failed mid-turn.
    Agent,
    /// Its thread's turn ended short of `end_turn` (output or step limit, a refusal).
    EndedEarly,
    /// A host restart cut it off and it couldn't pick up.
    Restart,
    /// Its thread ran no turn any more and no end ever arrived, twice (`sweep`).
    Lost,
    /// It was asked for its report (`settling`) and gave none.
    NoReport,
    /// A routine run went past its time limit.
    TimedOut,
    /// No longer given: a task now waits on what its thread leaves running in the background. Kept because an ended
    /// task saved with it must still read: one unknown value makes `tasks::load` read the whole box as empty.
    Background,
}

/// State of the boxes that lives only while the host runs.
pub struct Work {
    /// Bot → the hops of the reports its running turn answers: a task added there carries them on.
    chain: Mutex<HashMap<String, u8>>,
    /// Bot → the tasks its running turn added: a turn the user stops takes them with it.
    added: Mutex<HashMap<String, Vec<String>>>,
    /// Held across each change to a box (`tasks::change`).
    boxes: Mutex<()>,
    /// Bot → its box's next hourly look (`sweep`), while the box holds work.
    sweeps: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    /// Task → the request of another bot it answers (`sources`), which owns the exchange's notices and the reply.
    /// Gone with the host process: a request is never replayed.
    requests: Mutex<HashMap<String, crate::chat::team::BotRequest>>,
    /// What the watchdog remembers of the threads it looks at (`watch`).
    watch: Mutex<watch::Memory>,
    /// Thread → the question of its bot's it hasn't answered (`reply`). Gone with the host process: an answer that
    /// comes after a restart is the thread's report's.
    replies: Mutex<HashMap<String, reply::Pending>>,
    /// Thread → its question to its bot that waits for the answer (`ask_chat`).
    questions: Mutex<HashMap<String, ask_chat::Waiting>>,
    /// Thread → its pull request's last look (`pull`).
    pulls: pull::Looks,
    /// Bot → the header rings its `work` last carried (`plan_ring`).
    rings: plan_ring::Rings,
    /// Thread → the close held until its asked-to-stop turn is over (the actor's own end, or the timeout).
    stopping: Mutex<HashMap<String, PendingClose>>,
    /// Next identity for a held close: an old timer may only close the entry it was made for.
    stop_seq: std::sync::atomic::AtomicU64,
    /// Task → the generation of its latest reopen, together with whether cleanup has entered its destructive
    /// window. Held under `boxes`, the same lock `thread::send` takes to reopen: a close captures the task's
    /// generation before settling and re-reads it under `boxes` at the last point it can still give up the
    /// worktree. Reopening an unrelated task moves only its own entry, so it cannot discard this close. An entry
    /// stays while the task is worked on or closed; a task whose close commits and whose worktree is gone drops
    /// its entry, so the map does not grow without bound.
    pub(super) reopen: Mutex<HashMap<String, Reopen>>,
    /// `STOP_CLOSE_TIMEOUT` scheduler. Production uses a Tokio sleep; tests can inject a handle to fire it without
    /// waiting twenty seconds or relying on a paused Tokio clock shared by spawned tasks.
    stop_timer: Mutex<StopTimer>,
    #[cfg(test)]
    actor_exit_timeout: Mutex<Option<Duration>>,
    #[cfg(test)]
    stop_race: Mutex<Option<Box<dyn Fn() + Send>>>,
    #[cfg(test)]
    close_race: Mutex<Option<Box<dyn Fn() + Send>>>,
    #[cfg(test)]
    settle_race: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// What schedules a held close's independent timeout.
#[derive(Clone)]
enum StopTimer {
    Tokio,
    #[cfg(test)]
    Injected(std::sync::mpsc::Sender<(String, u64)>),
}

impl Default for Work {
    fn default() -> Self {
        Self {
            chain: Mutex::default(),
            added: Mutex::default(),
            boxes: Mutex::default(),
            sweeps: Mutex::default(),
            requests: Mutex::default(),
            watch: Mutex::default(),
            replies: Mutex::default(),
            questions: Mutex::default(),
            pulls: pull::Looks::default(),
            rings: plan_ring::Rings::default(),
            stopping: Mutex::default(),
            stop_seq: std::sync::atomic::AtomicU64::new(0),
            reopen: Mutex::default(),
            stop_timer: Mutex::new(StopTimer::Tokio),
            #[cfg(test)]
            actor_exit_timeout: Mutex::new(None),
            #[cfg(test)]
            stop_race: Mutex::new(None),
            #[cfg(test)]
            close_race: Mutex::new(None),
            #[cfg(test)]
            settle_race: Mutex::new(None),
        }
    }
}

/// A task's reopen generation and whether its close has entered the window where it kills leftovers and unlinks
/// shared folders. Both move under `boxes`, so a reopen sees the blocked window before it touches the worktree and
/// a close sees the reopen before it destroys anything.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Reopen {
    pub(super) seq: u64,
    pub(super) blocked: bool,
}

/// What follows a task's close, once its stopped turn has given the worktree back.
type CloseThen = Box<dyn FnOnce(&Arc<Hub>) + Send>;

/// A task's end held back until its running turn is no longer using the worktree.
struct PendingClose {
    at: Instant,
    id: u64,
    bot: String,
    task: String,
    over: Over,
    then: CloseThen,
    /// The task's reopen generation when this close's end was made. If it has moved by the time the close commits,
    /// a message reopened this task and this stale `Over` must not settle its worktree.
    seq: u64,
    /// How many times a timeout found a continued turn still using the worktree.
    retries: u32,
    /// `finished` kept this close because a message still waited: the timeout must re-check the continued turn.
    guarded: bool,
    /// Set only on the forced-cleanup path: the stopped actor whose exit the close waits for, up to a deadline.
    actor: Option<tokio::task::JoinHandle<()>>,
}

impl Work {
    pub fn answering(&self, bot: &str, hops: u8) {
        self.chain.locked().insert(bot.to_owned(), hops);
    }

    /// `bot`'s report turn in a group ended (`chat::group::speak`): a task it adds from now on starts a chain.
    pub fn answered(&self, bot: &str) {
        self.chain.locked().remove(bot);
    }

    pub(crate) fn hops(&self, bot: &str) -> u8 {
        self.chain.locked().get(bot).copied().unwrap_or(0)
    }

    /// Captures `task`'s reopen generation while the caller already holds `boxes`: the point after which only a
    /// message to that same task may invalidate this close. `reopen` is only ever written under `boxes`, so this
    /// read is atomic with those writes without taking `boxes` again — taking it here would deadlock the box
    /// lock its caller already holds.
    pub(super) fn reopen_seq_under_boxes(&self, task: &str) -> u64 {
        self.reopen.locked().entry(task.to_owned()).or_default().seq
    }

    /// Captures `task`'s reopen generation under `boxes` for callers that do not already hold it.
    pub(super) fn reopen_seq(&self, task: &str) -> u64 {
        let _boxes = self.boxes.locked();
        self.reopen_seq_under_boxes(task)
    }

    /// Whether `task`'s close may still commit. Holds `boxes` while reading the generation, so a reopen of this
    /// task cannot land between the check and the caller's settle. Callers read `stopping` separately, before
    /// taking `boxes`: nesting the two locks here would deadlock a close that has just left `stopping`.
    fn close_is_current(&self, hub: &Hub, task: &str, seq: u64) -> bool {
        let _boxes = self.boxes.locked();
        let _ = hub;
        self.reopen.locked().get(task).is_none_or(|r| r.seq == seq)
    }

    /// Releases a close's claim on `task`'s generation entry. A newer reopen keeps its own entry; a close that
    /// lost to one drops only the generation it captured.
    pub(super) fn drop_reopen(&self, task: &str, seq: u64) {
        let _boxes = self.boxes.locked();
        let mut reopen = self.reopen.locked();
        if reopen.get(task).is_some_and(|r| r.seq == seq && !r.blocked) {
            reopen.remove(task);
        }
    }

    /// Test handle: the generation captured for a task's close path.
    #[cfg(test)]
    pub(crate) fn reopen_generation(&self, task: &str) -> u64 {
        self.reopen.locked().get(task).map_or(0, |r| r.seq)
    }
}

/// The hop that work `bot`'s running turn adds, or has go on, takes in its chain (work that goes on in a row with no
/// message of the user's in between: a report's turn adding the next task, or telling an ended thread to go on). Near
/// the usage limit of `bot`'s agent or the one its threads start on, the chain pauses (`limit`): the user gets the
/// Continue notice in `chat` and the bot [`limit::PAUSED`].
fn next_hop(hub: &Hub, bot: &BotConfig, chat: &str, turn: &str) -> Result<u8, &'static str> {
    use crate::chat::team::limit;
    let hops = limit::brake(hub, chat, turn, limit::Via::Work, [bot, &crate::agent::fallback::threads(bot)])?;
    Ok(hops.saturating_add(1))
}

/// `bot`'s thread bots, without its group chats (`chat::group::chats`), which aren't the box's.
pub fn of(store: &Store, bot: &str) -> Vec<BotConfig> {
    let rows = store.thread_bots().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't list threads");
        Vec::new()
    });
    let mut threads: Vec<BotConfig> =
        rows.into_iter().map(|r| r.config).filter(|c| c.in_box() && c.thread_of.as_deref() == Some(bot)).collect();
    threads.sort_by_key(|c| c.created_at);
    threads
}

/// What `thread`, one of bot `cfg`'s, takes from it as it is now: computer use and Manage the team, only while the
/// bot has them, when its chats are summarized, and its mode (`tasks::approval_of`; `tasks`: the bot's box).
fn follow(cfg: &BotConfig, tasks: &[Task], thread: &mut BotConfig) {
    thread.computer = cfg.computer;
    thread.manage_team = cfg.manage_team;
    thread.compaction = cfg.compaction;
    thread.harness_memory = cfg.harness_memory;
    thread.codync_memory = cfg.codync_memory;
    thread.remember_person = cfg.remember_person;
    let approval = tasks::approval_of(cfg, tasks, thread);
    thread.mode = approval.mode;
}

/// `cfg`'s fallbacks, computer use, Manage the team, compaction, memory switches or mode changed: its threads fall back the same way
/// from their next agent on, as the bot does, and take the rest from it (`follow`; a running turn switches mode right
/// away where the agent can, see `Cmd::Reconfigure`). Under the box's lock, which a new or reopened thread is saved under
/// as the bot then reads, so none misses this change; read, saved and sent under one lock, so nothing a thread saves
/// meanwhile is lost and a later change reaches it after this one.
pub fn bot_changed(hub: &Hub, cfg: &BotConfig) {
    let _boxes = hub.work.boxes.locked();
    let _g = hub.emit_lock.locked();
    // The bot as saved now, not as this caller saved it: two changes at once reach the threads in the order they
    // were saved, the later one last.
    let saved = hub.store.bot(&cfg.id).ok().flatten().filter(|row| !row.deleted).map(|row| row.config);
    let cfg = saved.as_ref().unwrap_or(cfg);
    let mut threads = of(&hub.store, &cfg.id);
    let tasks = tasks::load(&hub.store, &cfg.id);
    // Each thread's chain is its head (what it was started on or switched to, else the bot's own) with the bot's
    // chain behind it (`fallback::chain`): with Thread settings on the threads' own.
    let chain = crate::agent::fallback::threads(cfg);
    for thread in &mut threads {
        crate::agent::fallback::chain::follow(thread, &chain);
        follow(cfg, &tasks, thread);
    }
    if let Err(error) = hub.store.save_bots(&threads) {
        tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't give its threads the bot's settings");
        analytics::approvals_sync_failed(hub, analytics::ApprovalsStage::Save);
        return;
    }
    for thread in threads.into_iter().filter(|thread| hub.has_actor(&thread.id)) {
        let id = thread.id.clone();
        if let Err(error) = hub.send_cmd(&id, Cmd::Reconfigure(Box::new(thread))) {
            tracing::warn!(thread = %id, error = format!("{error:#}"), "couldn't give a thread its bot's settings");
        }
    }
}

/// Thread `thread` of `bot`'s, saved as it follows its bot now (`follow`; `tasks`: the box, held under its lock): a
/// thread back from the archive missed every change while it was parked.
fn follow_now(hub: &Hub, bot: &str, tasks: &[Task], thread: &str) {
    let _g = hub.emit_lock.locked();
    let (Ok(Some(cfg)), Ok(Some(mut row))) = (hub.store.bot(bot), hub.store.bot(thread)) else { return };
    follow(&cfg.config, tasks, &mut row.config);
    if let Err(error) = hub.store.save_bot(&row.config) {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't give a thread its bot's settings");
        analytics::approvals_sync_failed(hub, analytics::ApprovalsStage::Save);
    }
}

/// At host start, before threads resume: each takes from its bot what `bot_changed` keeps so from then on (a row
/// saved before that, or one a failed save left behind).
fn align_threads(hub: &Hub) {
    let _g = hub.emit_lock.locked();
    // Each bot and its box, read once for all its threads.
    let mut bots: HashMap<String, Option<(BotConfig, Vec<Task>)>> = HashMap::new();
    let aligned: Vec<BotConfig> = hub
        .store
        .thread_bots()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| {
            let was = row.config;
            let bot = bots.entry(was.owner().to_owned()).or_insert_with_key(|owner| {
                let cfg = hub.store.bot(owner).ok().flatten()?.config;
                let tasks = tasks::load(&hub.store, owner);
                Some((cfg, tasks))
            });
            let (cfg, tasks) = bot.as_ref()?;
            let mut aligned = was.clone();
            follow(cfg, tasks, &mut aligned);
            let stale = was.mode != aligned.mode;
            if stale {
                analytics::approvals_sync_failed(hub, analytics::ApprovalsStage::Stale);
            }
            let rest = |c: &BotConfig| (c.computer, c.manage_team, c.compaction);
            (stale || rest(&was) != rest(&aligned)).then_some(aligned)
        })
        .collect();
    if let Err(error) = hub.store.save_bots(&aligned) {
        tracing::warn!(error = format!("{error:#}"), "couldn't give threads their bots' settings");
    }
}

/// What other bots and threads are told `cfg` is when its turn holds something they wait for: its bot's name, said
/// as a thread of it for a thread.
pub fn session_name(store: &Store, cfg: &BotConfig) -> String {
    let Some(bot) = cfg.thread_of.as_deref() else { return cfg.name.clone() };
    let name = store.bot(bot).ok().flatten().map_or_else(|| cfg.name.clone(), |row| row.config.name);
    format!("A thread of {name}")
}

/// The bot `id` is to the user: a thread's bot, else `id` itself.
pub fn owner(store: &Store, id: &str) -> String {
    let thread_of = store.bot(id).ok().flatten().and_then(|row| row.config.thread_of);
    thread_of.unwrap_or_else(|| id.to_owned())
}

/// The actor that waits on an approval card's answer: the thread that raised it, else in a group the member's group
/// chat there (`chat::group::chats`), else the chat's own.
pub fn card_actor(card: &Entry) -> String {
    if let Some(thread) = card.data["thread"]["id"].as_str() {
        return thread.to_owned();
    }
    match card.data["author"].as_str() {
        Some(member) if member != card.bot_id => crate::chat::group::chats::id(&card.bot_id, member),
        _ => card.bot_id.clone(),
    }
}

/// The task thread `cfg` works on.
fn task_of(store: &Store, cfg: &BotConfig) -> Option<Task> {
    tasks::of_thread(&tasks::load(store, cfg.thread_of.as_deref()?), &cfg.id).cloned()
}

/// The project folder the task of thread `cfg` was set to work in, when it names one.
pub fn task_folder(store: &Store, cfg: &BotConfig) -> Option<String> {
    task_of(store, cfg)?.setup.cwd
}

/// Changes the task thread `cfg` works on, for a change whose loss only costs a detail (`what`, for the log).
fn update(hub: &Hub, cfg: &BotConfig, what: &str, change: impl FnOnce(&mut Task)) -> bool {
    let Some(bot) = cfg.thread_of.as_deref() else { return false };
    let changed = tasks::change(hub, bot, |tasks| {
        let task = tasks::of_thread_mut(tasks, &cfg.id);
        Ok(task.map(change).is_some())
    });
    changed.unwrap_or_else(|error| {
        tracing::warn!(thread = %cfg.id, what, error = format!("{error:#}"), "couldn't save a task's detail");
        false
    })
}

/// The task thread `cfg` works on, as the cards it puts in its bot's chat name it ([`mark`]): its id and title.
pub fn card_task(store: &Store, cfg: &BotConfig) -> Option<(String, String)> {
    task_of(store, cfg).map(|task| (task.id, task.title))
}

/// What marks an entry a thread puts in its bot's chat as its task's (`data.author`, `data.thread`, `data.task`).
pub struct TaskMark {
    /// The thread's bot, whose chat it is.
    pub bot: String,
    thread: String,
    title: String,
    task: Option<String>,
}

impl TaskMark {
    /// The thread it marks as.
    pub fn thread(&self) -> &str {
        &self.thread
    }

    /// Marks `data`: to the user it is the bot's; an answer finds the thread by `data.thread.id` ([`card_actor`]).
    pub fn apply(&self, data: &mut Value) {
        data["author"] = self.bot.as_str().into();
        data["thread"] = json!({"id": self.thread, "title": self.title});
        data["task"] = self.task.clone().into();
    }
}

/// From thread `cfg`: what marks an entry in its bot's chat as its task's, named by what the user knows it by. None
/// for a bot's own.
pub fn mark(store: &Store, cfg: &BotConfig) -> Option<TaskMark> {
    // A group chat's cards go in the room it answers, as the room's other entries do.
    // A plan thread's cards stay in it: it is a conversation with the user of its own.
    let bot = cfg.thread_of.clone().filter(|_| cfg.in_box() && !cfg.plan)?;
    let (task, title) = card_task(store, cfg).unzip();
    Some(TaskMark { bot, thread: cfg.id.clone(), title: title.unwrap_or_default(), task })
}

/// Thread `cfg`'s session began on its task: once, so a later session of the thread (a restart, a fallback) doesn't
/// make the task's worktree again.
pub fn began(hub: &Hub, cfg: &BotConfig) {
    if cfg.is_thread() && task_of(&hub.store, cfg).is_some_and(|task| !task.began) {
        update(hub, cfg, "its start", |task| task.began = true);
    }
}

/// `bot`'s own turn ended: the tasks it added may start now, since stopping that turn drops them. A turn the user
/// stopped takes the tasks it added with it.
pub fn turn_over(hub: &Arc<Hub>, bot: &str, stopped: bool) {
    hub.work.chain.locked().remove(bot);
    let added = hub.work.added.locked().remove(bot).unwrap_or_default();
    if stopped && !added.is_empty() {
        let dropped = tasks::change(hub, bot, |tasks| {
            tasks.retain(|i| !(i.status == Status::Waiting && added.contains(&i.id)));
            Ok(())
        });
        if let Err(error) = dropped {
            tracing::warn!(bot, error = format!("{error:#}"), "couldn't drop a stopped turn's work");
        }
    }
    dispatch::run(hub, bot, Some(bot));
    if stopped {
        close_after_stop(hub, bot);
    }
}

/// Thread `cfg`'s turn ended: its task says how, its result goes where its source reads it (the bot's own work: a
/// report, as a turn in the chat), and the dispatcher decides what the thread does next. A task the user stopped
/// reports nothing: they know. While a message the user wrote to its thread still waits for its turn the task isn't
/// over: that turn's end is its end. Nor while work the turn left runs in the background ([`Outcome::Waiting`]): the
/// task waits on it ([`phase::Phase::Background`]), its agent and session stay as they
/// are, and what the turn said is kept as progress. Nor when the turn said nothing to report: the host asks for the
/// report once ([`phase::Phase::Settling`]). Whether its agent and session stay for either.
pub fn finished(hub: &Arc<Hub>, cfg: &BotConfig, outcome: Outcome) -> bool {
    // A group chat has no task: its room turn's end is the room's (`chat::group`).
    let Some(bot) = cfg.thread_of.as_deref().filter(|_| cfg.in_box()) else { return false };
    let (owner, thread) = (bot.to_owned(), cfg.id.clone());
    let next = move |hub: &Arc<Hub>| dispatch::run(hub, &owner, Some(&thread));
    let left = matches!(outcome, Outcome::Waiting { .. });
    let mut goes_on = false;
    let mut settled = None;
    let mut asked = None;
    let mut unheard = false;
    let mut task_id = None;
    let mut seq = 0;
    let ended = tasks::change(hub, bot, |tasks| {
        unheard = thread::unheard(&hub.store, &cfg.id);
        goes_on = unheard;
        if unheard {
            return Ok(None);
        }
        let Some(task) = tasks::of_thread_mut(tasks, &cfg.id) else {
            return Ok(None);
        };
        match &outcome {
            Outcome::Waiting { text } => {
                // The turn asked for the report left work running instead: its report comes once that ends.
                if let Some(settling) = task.settling.take() {
                    settled_event(hub, cfg, settling.why, "background");
                }
                if let Some(text) = report_text(task, text.clone()) {
                    task.progress = Some(text);
                }
                goes_on = true;
                return Ok(None);
            }
            Outcome::Done(text)
                if task.settling.is_none()
                    && !task.source.is_routine()
                    && report_text(task, text.clone()).is_none()
                    && ask_for_report(hub, cfg, SettleWhy::NoText) =>
            {
                task.settling = Some(Settling::now(SettleWhy::NoText));
                settled = Some(SettleWhy::NoText);
                goes_on = true;
                return Ok(None);
            }
            _ => {}
        }
        asked = task.settling.map(|s| s.why);
        task_id = Some(task.id.clone());
        seq = hub.work.reopen_seq_under_boxes(task_id.as_deref().expect("the task was found"));
        Ok(end_claimed(tasks, &cfg.id, outcome))
    });
    if let Some(why) = settled {
        settled_event(hub, cfg, why, "asked");
    }
    if let (Some(why), Ok(Some((task, _)))) = (asked, &ended) {
        let action = match (task.status, task.failure) {
            (Status::Done, _) => "reported",
            (_, Some(Failure::NoReport)) => "no_report",
            _ => "ended",
        };
        settled_event(hub, cfg, why, action);
    }
    // Its turn may have opened or changed a pull request.
    pull::refresh(hub, bot, &cfg.id, pull::TURN_EVERY);
    // A thread's turn ends here, not in `work::turn_over`: a close held while an overdue stop asked this actor to
    // stop must go now that its task is gone. A turn that goes on (a waiting message, background work, a report
    // request) keeps its close; only a held close for this very thread is drained.
    let mut drained = false;
    if !goes_on && pending_close(hub, &cfg.id) {
        close_after_stop(hub, &cfg.id);
        drained = true;
    } else if unheard
        && pending_close(hub, &cfg.id)
        && let Some(pending) = hub.work.stopping.locked().get_mut(&cfg.id)
    {
        pending.guarded = true;
    }
    match ended {
        Ok(Some(over)) => {
            let task_id = task_id.expect("the task that ended was found under this boxes lock");
            // The box lock came off between `tasks::change` above and here. A `thread::send` in that window
            // reopens the task and takes its worktree back under that same lock, bumping the generation. The
            // final check holds the box lock, so no reopen can slip between it and `settle_then`.
            if close_is_current_and_unheard_clear(hub, &cfg.id, &task_id, seq) {
                close(hub, bot, &task_id, over, seq, next);
            } else {
                // A new turn owns the worktree; dispatch it rather than closing over the old task end.
                hub.work.drop_reopen(&task_id, seq);
                next(hub);
            }
        }
        Ok(None) => {
            if !drained {
                next(hub);
            }
        }
        Err(error) => {
            host_error!(hub, "couldn't save a task's end", thread = %cfg.id, error = format!("{error:#}"));
            if !drained {
                next(hub);
            }
        }
    }
    // Its agent stays for the request it was just sent, as for the work it left running.
    goes_on && (left || settled.is_some())
}

/// Thread `cfg`'s task still works, but nothing of it runs or waits any more (`why`): the host asks it for its report
/// once ([`phase::Phase::Settling`]); its task fails if none comes by [`phase::SETTLE_DEADLINE_MS`]. Once only: a
/// thread asked already isn't asked again.
pub fn settle(hub: &Arc<Hub>, cfg: &BotConfig, why: SettleWhy) {
    let Some(bot) = cfg.thread_of.as_deref().filter(|_| cfg.in_box()) else { return };
    let asked = tasks::change(hub, bot, |tasks| {
        let task = tasks::of_thread_mut(tasks, &cfg.id);
        let Some(task) = task.filter(|task| task.settling.is_none()) else { return Ok(false) };
        if !ask_for_report(hub, cfg, why) {
            return Ok(false);
        }
        task.settling = Some(Settling::now(why));
        Ok(true)
    });
    match asked {
        Ok(true) => settled_event(hub, cfg, why, "asked"),
        Ok(false) => {}
        Err(error) => host_error!(hub, "couldn't ask a thread for its report", thread = %cfg.id,
            error = format!("{error:#}")),
    }
}

/// The report thread `thread` of `bot` was asked for (`settle`) didn't come by its deadline: its task fails
/// (`NoReport`), with what it said along the way, unless a turn of it began or it reported meanwhile.
fn overdue(hub: &Arc<Hub>, bot: &str, thread: &str) {
    let ended = tasks::change(hub, bot, |tasks| {
        let task = tasks::of_thread(tasks, thread);
        let hard_cap = task.and_then(|t| t.settling).is_some_and(|s| s.overdue(true, now_ms()));
        let late = task.and_then(|task| task.settling).filter(|s| s.overdue(phase::busy(hub, thread), now_ms()));
        let Some(settling) = late else { return Ok(None) };
        Ok(end_claimed(tasks, thread, Outcome::Done(None)).map(|over| {
            let task = over.0.id.clone();
            let seq = hub.work.reopen_seq_under_boxes(&task);
            (over, settling.why, hard_cap, task, seq)
        }))
    });
    match ended {
        Ok(Some((over, why, hard_cap, task, seq))) => {
            // The absolute cap ended the task even while a resend waited. Clear that wait too, as stopping a task
            // does in `steer::stop_by`: a failed task must not keep saying it will send again.
            if hard_cap && let Err(error) = crate::agent::fallback::resend::let_go(hub, thread) {
                tracing::warn!(thread, error = format!("{error:#}"), "couldn't let go of a waiting resend");
            }
            if let Ok(Some(row)) = hub.store.bot(thread) {
                settled_event(hub, &row.config, why, "overdue");
            }
            let owner = bot.to_owned();
            let thread = thread.to_owned();
            let closing = thread.clone();
            close_or_wait_for_stop(hub, bot, &thread, &task, over, seq, move |hub| {
                dispatch::run(hub, &owner, Some(&closing));
            });
        }
        Ok(None) => {}
        Err(error) => {
            host_error!(hub, "couldn't end a task whose report never came", thread, error = format!("{error:#}"));
        }
    }
}

/// Ends `over` only once its thread's running turn has really stopped. `Cmd::Stop` only asks the actor: the agent
/// may still be in its `CANCEL_GRACE`, with the worktree in use, when the send returns. The actor closes the held end
/// from its own `turn_over` ([`close_after_stop`]); a missing actor or a turn that never reports back takes the timeout.
fn close_or_wait_for_stop(
    hub: &Arc<Hub>,
    bot: &str,
    thread: &str,
    task_id: &str,
    over: Over,
    seq: u64,
    then: impl FnOnce(&Arc<Hub>) + Send + 'static,
) {
    let running = hub.runtime(thread).started_at.is_some();
    if !running || !hub.has_actor(thread) {
        if close_is_current(hub, task_id, seq) {
            close(hub, bot, task_id, over, seq, then);
        } else {
            hub.work.drop_reopen(task_id, seq);
        }
        return;
    }
    let id = hub.work.stop_seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let pending = PendingClose {
        at: Instant::now(),
        id,
        bot: bot.to_owned(),
        task: task_id.to_owned(),
        over,
        then: Box::new(then),
        seq,
        retries: 0,
        guarded: false,
        actor: None,
    };
    schedule_stop_timeout(hub, thread, id);
    // Register before asking the actor to stop: the actor's `finished` can run inside `send_cmd`, and it must
    // find this close to guard a turn a waiting message keeps going.
    let older = {
        let mut stopping = hub.work.stopping.locked();
        stopping.insert(thread.to_owned(), pending)
    };
    if let Some(PendingClose { bot, task, over, then, seq, .. }) = older {
        // Two deadlines while one turn is stopping: the newer end replaces the older, which closes at once so a
        // stream of stops can't hold a worktree forever. The lock is released before `close`.
        if close_is_current(hub, &task, seq) {
            close(hub, &bot, &task, over, seq, then);
        } else {
            hub.work.drop_reopen(&task, seq);
        }
    }
    if !send_stop(hub, thread) {
        // Only take our own entry: a `finished` that raced the send may have consumed it already.
        let rollback = {
            let mut stopping = hub.work.stopping.locked();
            if stopping.get(thread).is_some_and(|pending| pending.id == id) {
                stopping
                    .remove(thread)
                    .map(|PendingClose { bot, task, over, then, seq, .. }| (bot, task, over, then, seq))
            } else {
                None
            }
        };
        if let Some((bot, task, over, then, seq)) = rollback
            && close_is_current(hub, &task, seq)
        {
            close(hub, &bot, &task, over, seq, then);
        }
    }
}

/// Asks `thread`'s actor to stop. The test hook runs where the actor's `finished` can: inside the send, not as a
/// separate statement after it, so moving the send in a test moves the hook with it. False: the actor wasn't asked.
fn send_stop(hub: &Arc<Hub>, thread: &str) -> bool {
    let sent = hub.send_cmd(thread, Cmd::Stop).is_ok();
    #[cfg(test)]
    if let Some(hook) = hub.work.stop_race.locked().take() {
        hook();
    }
    sent
}

/// Watches `thread`'s held close for `STOP_CLOSE_TIMEOUT` on its own, not on the watchdog's five-minute look. The
/// token makes a stale timer harmless: it closes only the entry it was scheduled for, never a replacement's.
fn schedule_stop_timeout(hub: &Arc<Hub>, thread: &str, id: u64) {
    let injected: Option<std::sync::mpsc::Sender<(String, u64)>> = {
        let timer = hub.work.stop_timer.locked();
        match &*timer {
            #[cfg(test)]
            StopTimer::Injected(tx) => Some(tx.clone()),
            StopTimer::Tokio => None,
        }
    };
    if let Some(tx) = injected {
        let _ = tx.send((thread.to_owned(), id));
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let hub = Arc::downgrade(hub);
    let thread = thread.to_owned();
    runtime.spawn(async move {
        tokio::time::sleep(STOP_CLOSE_TIMEOUT).await;
        let Some(hub) = hub.upgrade() else { return };
        take_stop_timeout(&hub, &thread, id);
    });
}

/// Enter the actor-exit wait after a forced stop, handing `pending` to a bounded task instead of settling inline.
/// `None`: the close was rescheduled for another stop round, or handed off and must not be settled by the caller.
fn await_actor_exit(hub: &Arc<Hub>, thread: &str, pending: Option<PendingClose>) -> Option<PendingClose> {
    let mut pending = pending?;
    let Some(actor) = pending.actor.take() else { return Some(pending) };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return Some(pending) };
    let hub = Arc::clone(hub);
    let thread = thread.to_owned();
    runtime.spawn(async move {
        if tokio::time::timeout(actor_exit_timeout(&hub), actor).await.is_err() {
            tracing::warn!(thread, "the stopped actor outlasted its exit deadline; settling its worktree anyway");
        }
        settle_forced_close(&hub, pending);
    });
    None
}

/// The settle half of a forced close, after the actor is gone (or its exit deadline expired).
fn settle_forced_close(hub: &Arc<Hub>, pending: PendingClose) {
    let PendingClose { bot, task, over, then, seq, .. } = pending;
    tracing::warn!(task, "a stopped turn outlasted every stop retry; settling its worktree after its actor exited");
    if close_is_current(hub, &task, seq) {
        close(hub, &bot, &task, over, seq, then);
    } else {
        hub.work.drop_reopen(&task, seq);
    }
}

/// Closes `thread`'s held close only if it still carries identity `id`.
fn take_stop_timeout(hub: &Arc<Hub>, thread: &str, id: u64) {
    let due = {
        let mut stopping = hub.work.stopping.locked();
        if stopping.get(thread).is_none_or(|pending| pending.id != id) {
            return;
        }
        let mut pending = stopping.remove(thread).expect("its identity matched");
        if guard_continued_turn(hub, thread, &mut pending) {
            stopping.insert(thread.to_owned(), pending);
            return;
        }
        Some(pending)
    };
    let Some(due) = due else { return };
    let Some(due) = await_actor_exit(hub, thread, Some(due)) else { return };
    {
        let PendingClose { bot, task, over, then, seq, .. } = due;
        tracing::warn!(thread, "a stop took too long to report back; closing its work anyway");
        if close_is_current(hub, &task, seq) {
            close(hub, &bot, &task, over, seq, then);
        } else {
            hub.work.drop_reopen(&task, seq);
        }
    }
}

/// A timeout is not a licence to settle a worktree a continued turn still reads: `Cmd::Stop` drains only the queue
/// at the time it was sent, so a message arriving after it can start another turn. Stop that turn again and wait
/// another bounded round; once the retries run out, stop the actor for good before letting cleanup proceed.
fn guard_continued_turn(hub: &Arc<Hub>, thread: &str, pending: &mut PendingClose) -> bool {
    let continued =
        pending.guarded && (thread::unheard(&hub.store, thread) || hub.runtime(thread).started_at.is_some());
    if !continued {
        return false;
    }
    if pending.retries < STOP_CLOSE_RETRIES {
        pending.retries += 1;
        let _ = hub.send_cmd(thread, Cmd::Stop);
        pending.at = Instant::now();
        pending.id = hub.work.stop_seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        schedule_stop_timeout(hub, thread, pending.id);
        tracing::warn!(
            thread,
            retry = pending.retries,
            "a continued turn still uses the worktree; stopping it and waiting again"
        );
        return true;
    }
    tracing::warn!(thread, "a continued turn outlasted every stop retry; stopping its actor before cleanup");
    pending.actor = hub.stop_actor(thread);
    hub.set_runtime(thread, |rt| rt.started_at = None);
    false
}

/// Test handle: take the injected stop-timeout scheduler, yielding the handles it scheduled.
#[cfg(test)]
pub(crate) fn inject_stop_timer(hub: &Arc<Hub>) -> std::sync::mpsc::Receiver<(String, u64)> {
    let (tx, rx) = std::sync::mpsc::channel();
    *hub.work.stop_timer.locked() = StopTimer::Injected(tx);
    rx
}

/// Test handle: shorten the actor-exit deadline so the timeout path can be exercised without a five-second wait.
#[cfg(test)]
pub(crate) fn shorten_actor_exit_timeout(hub: &Hub, timeout: Duration) {
    *hub.work.actor_exit_timeout.locked() = Some(timeout);
}

/// Test handle: fire a scheduled stop timeout by its identity, exactly as the real timer would.
#[cfg(test)]
pub(crate) fn fire_stop_timeout(hub: &Arc<Hub>, thread: &str, id: u64) {
    take_stop_timeout(hub, thread, id);
}

/// The actor's turn ended after a stop: close what was held for it.
fn close_after_stop(hub: &Arc<Hub>, thread: &str) {
    // Don't hold `stopping` across the box lock: `thread::send` takes the box lock to reopen, and nested locks
    // here would stall that very writer. Take the pending close under `stopping`, then check the generation
    // under the box lock at the last point before `settle_then`.
    let pending = {
        let mut stopping = hub.work.stopping.locked();
        stopping.remove(thread)
    };
    let Some(pending) = pending else { return };
    let PendingClose { bot, task, over, then, seq, .. } = pending;
    if close_is_current_and_unheard_clear(hub, thread, &task, seq) {
        close(hub, &bot, &task, over, seq, then);
    } else {
        hub.work.drop_reopen(&task, seq);
    }
}

/// Closes stops whose turn never reported back. The watchdog's look calls it, so no other timer is needed and a
/// lost actor can't leave a task waiting on a receipt forever.
pub(crate) fn take_timed_out_stops(hub: &Arc<Hub>) {
    let due: Vec<(String, PendingClose)> = {
        let mut stopping = hub.work.stopping.locked();
        let (due, kept) = stopping.drain().partition(|(_, pending)| pending.at.elapsed() >= STOP_CLOSE_TIMEOUT);
        *stopping = kept;
        due.into_iter().collect()
    };
    for (thread, mut pending) in due {
        if guard_continued_turn(hub, &thread, &mut pending) {
            hub.work.stopping.locked().insert(thread, pending);
            continue;
        }
        let Some(pending) = await_actor_exit(hub, &thread, Some(pending)) else { continue };
        let PendingClose { bot, task, over, then, seq, .. } = pending;
        tracing::warn!(thread, "a stop took too long to report back; closing its work anyway");
        if close_is_current(hub, &task, seq) {
            close(hub, &bot, &task, over, seq, then);
        } else {
            hub.work.drop_reopen(&task, seq);
        }
    }
}

/// Test handle: whether a close is held for `thread`'s stop.
#[cfg(test)]
pub(crate) fn stop_held(hub: &Hub, thread: &str) -> bool {
    pending_close(hub, thread)
}

/// Whether a close is held for `thread`'s stop.
fn pending_close(hub: &Hub, thread: &str) -> bool {
    hub.work.stopping.locked().contains_key(thread)
}

/// Test handle: acts as the thread's actor reporting its stopped turn over.
#[cfg(test)]
pub(crate) fn stop_reported(hub: &Arc<Hub>, thread: &str) {
    close_after_stop(hub, thread);
}

/// Test handle: the identity of the close currently held for `thread`, after a guarded timeout reschedules it.
#[cfg(test)]
pub(crate) fn pending_stop_id(hub: &Hub, thread: &str) -> Option<u64> {
    hub.work.stopping.locked().get(thread).map(|pending| pending.id)
}

/// Test handle: makes a held stop old enough for the timeout sweep to take it.
#[cfg(test)]
pub(crate) fn expire_stop(hub: &Hub, thread: &str) {
    if let Some(pending) = hub.work.stopping.locked().get_mut(thread) {
        pending.at = Instant::now().checked_sub(STOP_CLOSE_TIMEOUT).expect("a timeout in the past");
    }
}

/// Whether thread `cfg` still works on a task of its bot's.
pub fn works_on(store: &Store, cfg: &BotConfig) -> bool {
    task_of(store, cfg).is_some()
}

/// Posts the host's request for thread `cfg`'s report (`why`) in its thread. Whether it could.
fn ask_for_report(hub: &Arc<Hub>, cfg: &BotConfig, why: SettleWhy) -> bool {
    if let Err(error) = thread::post_to(hub, cfg, json!({"text": prompts::settle(why), "from": "host"})) {
        host_error!(hub, "couldn't ask a thread for its report", thread = %cfg.id, error = format!("{error:#}"));
        return false;
    }
    true
}

/// `thread_settled`: what came of the host's request for thread `cfg`'s report (`action`: `asked`, `reported`,
/// `no_report`, `ended` otherwise (failed, stopped), `background` when the asked turn left work running instead,
/// `overdue` when its deadline passed).
fn settled_event(hub: &Hub, cfg: &BotConfig, why: SettleWhy, action: &str) {
    let properties = json!({"action": action, "why": why, "agent": cfg.backend});
    analytics::capture(hub, Event::ThreadSettled, properties.as_object().cloned().unwrap_or_default());
}

/// A task that just ended, with its worktree when that is to be looked over before its report says where the
/// work is.
type Over = (Task, Option<Worktree>);

/// [`end`], with the ended task's worktree claimed.
fn end_claimed(tasks: &mut [Task], thread: &str, outcome: Outcome) -> Option<Over> {
    let mut task = end(tasks, thread, outcome)?;
    let worktree = worktree::claim(tasks, &task.id);
    // Held for the work that follows it, but its thread removed it: its report says so, not that work goes on there.
    if worktree.is_none()
        && let Some(held) = tasks.iter_mut().find(|i| i.id == task.id).and_then(|i| i.worktree.as_mut())
        && worktree::gone_meanwhile(held)
    {
        task.worktree = Some(held.clone());
    }
    Some((task, worktree))
}

/// [`Work::close_is_current`] and no message of the thread's still waits: the actor's own end (and a turn that
/// goes on) leaves the close held for that turn, as before the generation guard.
fn close_is_current_and_unheard_clear(hub: &Arc<Hub>, thread: &str, task: &str, seq: u64) -> bool {
    hub.work.close_is_current(hub, task, seq) && !thread::unheard(&hub.store, thread)
}

/// Whether `task`'s close captured the generation it still has. Per task, so closing one worktree is unaffected by
/// a message that reopens another.
fn close_is_current(hub: &Arc<Hub>, task: &str, seq: u64) -> bool {
    hub.work.close_is_current(hub, task, seq)
}

/// A task close's guard against a message reopening its worktree while it is being settled. Carried into the exact
/// point before a filesystem removal so the check and the removal share the box lock `thread::send` takes.
pub(super) struct CloseGuard {
    pub(super) hub: Arc<Hub>,
    pub(super) task: String,
    pub(super) seq: u64,
}

/// `bot`'s task ended: its worktree is looked over if it has one to, it says so and its result goes where its
/// source reads it ([`ended`]), and `then` follows.
fn close(
    hub: &Arc<Hub>,
    bot: &str,
    task_id: &str,
    over: Over,
    seq: u64,
    then: impl FnOnce(&Arc<Hub>) + Send + 'static,
) {
    let (task, worktree) = over;
    debug_assert_eq!(task_id, &task.id, "a close must settle the worktree under its real task id");
    let id = task.id.clone();
    let Some(worktree) = worktree else {
        // One its thread removed meanwhile (`end_claimed`) takes its dev servers along.
        if let Some(gone) = task.worktree.as_ref().filter(|w| w.left == worktree::Left::Gone) {
            worktree::end_servers_in(hub, gone);
        }
        ended(hub, bot, &task);
        hub.work.drop_reopen(&id, seq);
        return then(hub);
    };
    let owner = bot.to_owned();
    #[cfg(test)]
    if let Some(hook) = hub.work.close_race.locked().take() {
        hook();
    }
    worktree::settle_then_guarded(hub, bot, task_id, worktree, Some(leftovers::When::TaskEnd), Some(seq), move |hub| {
        let task = tasks::load(&hub.store, &owner).into_iter().find(|i| i.id == id).unwrap_or(task);
        ended(hub, &owner, &task);
        hub.work.drop_reopen(&id, seq);
        then(hub);
    });
}

/// Ends the task `thread` works on, in `tasks`. None: it has none (stopped, or it gave way), or a host restart or a
/// lost thread cut it off for the first time and it waits again.
fn end(tasks: &mut [Task], thread: &str, outcome: Outcome) -> Option<Task> {
    let front = tasks::front(tasks);
    let task = tasks::of_thread_mut(tasks, thread)?;
    let progress = task.progress.take();
    let (status, result, failure) = match outcome {
        // Only the bot's own work starts again: a routine run or a request done twice could act twice.
        Outcome::Failed(Failure::Restart | Failure::Lost, _) if !task.restarted && task.source.own() => {
            task.progress = progress;
            task.set_aside(front);
            task.restarted = true;
            task.cut_in = true;
            return None;
        }
        // Its agent's work ended with no turn of its own after it: what the thread said last is all there is.
        Outcome::Done(text) | Outcome::Waiting { text } => {
            match report_text(task, text) {
                Some(text) => {
                    let (text, joined) = with_progress(task, text, progress.as_deref());
                    // Kept on the ended task only when it went into the report (`work_finished`'s `progressJoined`).
                    task.progress = progress.filter(|_| joined);
                    (Status::Done, Some(Ok(text)), None)
                }
                // A routine run with nothing to tell says nothing (`(pass)`), unless the host asked it for its report.
                None if task.source.is_routine() && task.settling.is_none() => {
                    (Status::Done, Some(Ok(String::new())), None)
                }
                // Asked for its report and gave none (`settling`): what it said along the way is all there is.
                None => {
                    let why = match progress {
                        Some(said) => format!("it ended without a report. What it said last along the way:\n\n{said}"),
                        None => "it ended without a report".to_owned(),
                    };
                    (Status::Failed, Some(Err(why)), Some(Failure::NoReport))
                }
            }
        }
        Outcome::Failed(failure, why) => (Status::Failed, Some(Err(why)), Some(failure)),
        // To its bot, and in the box, a turn that never began; only `work_finished` tells the two apart.
        Outcome::Undispatched(why) => {
            task.undispatched = true;
            (Status::Failed, Some(Err(why)), Some(Failure::Start))
        }
        Outcome::Stopped => (Status::Stopped, None, None),
    };
    task.status = status;
    task.ended_at = Some(now_ms());
    task.result = result.as_ref().map(|r| r.clone().unwrap_or_else(|why| why)).filter(|r| !r.is_empty());
    task.failure = failure;
    task.report = result.map(|outcome| Report {
        task: task.id.clone(),
        title: task.title.clone(),
        outcome,
        hops: task.hops,
        worktree: None,
        told: std::mem::take(&mut task.told),
    });
    Some(task.clone())
}

/// A report the host asked for (`settling`) too short to stand alone (under [`POINTER_MAX`] characters, "see above")
/// after a longer message the round said along the way (`progress`) starts with that message, so the chat never gets a
/// pointer to words it never saw. A report the thread gave by itself is its own.
/// The report, and whether it took the progress in.
fn with_progress(task: &Task, text: String, progress: Option<&str>) -> (String, bool) {
    match progress {
        Some(said)
            if task.settling.is_some()
                && text.chars().count() < POINTER_MAX
                && said.len() > text.len()
                && !text.contains(said) =>
        {
            let most = if task.source.own() { MAX_REPORT } else { usize::MAX };
            (codync_agent::acp::truncate(&format!("{said}\n\n{text}"), most), true)
        }
        _ => (text, false),
    }
}

/// What its thread's last message gives as `task`'s report: one to the bot's own turn carries only so much; a routine
/// run's or a request's result is posted whole, as its message.
fn report_text(task: &Task, text: Option<String>) -> Option<String> {
    let most = if task.source.own() { MAX_REPORT } else { usize::MAX };
    text.map(|t| codync_agent::acp::truncate(t.trim(), most)).filter(|t| !t.is_empty())
}

/// `work_finished` for `task`, which just ended. `agent`: the one its thread was given, where a thread took it (a turn
/// that fell back names the agent it ran on in `turn_finished`).
fn finished_properties(task: &Task, agent: Option<&str>) -> serde_json::Map<String, Value> {
    let mut properties = json!({
        "outcome": task.status,
        "minutes": (now_ms() - task.started_at.unwrap_or(task.created_at)) / 60_000,
        "source": task.source.kind(), "worktree": task.worktree.is_some(),
        "kind": task.kind.as_str(), "fromPlan": task.from_plan.is_some(), "fromGroup": task.chat.group().is_some(),
    });
    // A plan whose turn ended with no work started from it stays open (`planOpen`); a plan ended done without it is
    // the bug of a plan thread moving to Done before the user started it.
    if plan::is_open(task) {
        properties["planOpen"] = true.into();
    }
    if let Some(started) = task.started_at {
        properties["waitedMs"] = (started - task.created_at).max(0).into();
    }
    if let Some(agent) = agent {
        properties["agent"] = agent.into();
    }
    if let Some(failure) = task.failure {
        properties["error"] = if task.undispatched { "dispatch".into() } else { json!(failure) };
    }
    match task.worktree.as_ref().map(|w| w.left) {
        Some(worktree::Left::Kept) => properties["kept"] = true.into(),
        Some(worktree::Left::Gone) => properties["worktreeGone"] = true.into(),
        Some(worktree::Left::InUse | worktree::Left::Settling | worktree::Left::Removed) | None => {}
    }
    if task.place == worktree::Place::NoWorktree {
        properties["worktreeFailed"] = true.into();
    }
    // Its report only pointed back to what it said along the way, which it now starts with (`with_progress`).
    if task.progress.is_some() {
        properties["progressJoined"] = true.into();
    }
    properties.as_object().cloned().unwrap_or_default()
}

/// Sends what `task` came to where its source reads it: the bot's own work, as a turn in the chat it was started
/// from (its own, or its chat in a group, `chat::group::speak`); a routine run, as the routine's message there; a
/// request, as the asking bot's reply; a thread the user started, nowhere (they read it there). A report that can't be
/// handed on stays on its task for the next host start.
fn deliver(hub: &Hub, bot: &str, task: &Task) {
    if task.source.is_bot() {
        // With where its work is, as its worktree stands now.
        let Some(report) = task.report.clone().map(|report| Report { worktree: task.worktree.clone(), ..report })
        else {
            return;
        };
        if let Some(group) = task.chat.group() {
            crate::chat::group::speak::report(hub, bot, group, report);
        } else if let Err(error) = hub.send_cmd(bot, Cmd::TaskReport(report)) {
            tracing::warn!(task = task.id, error = format!("{error:#}"), "couldn't hand a task's report to its bot");
        }
    } else if sources::deliver(hub, bot, task) && task.report.is_some() {
        // Nothing of the bot's takes a turn for it: it has arrived.
        reported(hub, bot, std::slice::from_ref(&task.id));
    }
}

/// `thread`'s task ended or was set aside: what it waited on goes unanswered (its reply, its question to its chat, its
/// open choice card).
fn task_over(hub: &Hub, thread: &str) {
    reply::forget(hub, thread);
    ask_chat::forget(hub, thread);
    // Its actor may be gone already: then nothing of it waits.
    let _ = hub.send_cmd(thread, Cmd::TaskOver);
}

/// `task` of `bot` ended: says so (`work_finished`), and its result goes where its source reads it.
fn ended(hub: &Hub, bot: &str, task: &Task) {
    if let Some(thread) = &task.thread {
        task_over(hub, thread);
    }
    let thread = task.thread.as_deref().and_then(|thread| hub.store.bot(thread).ok().flatten());
    let agent = thread.as_ref().map(|thread| thread.config.backend.as_str());
    analytics::capture(hub, Event::WorkFinished, finished_properties(task, agent));
    deliver(hub, bot, task);
    // Started from a group with no report for its bot to tell the room: the room still sees it end.
    if let (Some(group), Some(line), None) =
        (task.chat.group(), crate::chat::group::work::line_of(task.status), &task.report)
        && task.source.is_bot()
    {
        let result = task.result.as_deref();
        crate::chat::group::work::ended(hub, bot, group, &task.id, &task.title, line, result);
    }
}

/// A deleted bot's box goes with it, and so do the requests it hadn't answered.
pub fn forget(hub: &Hub, bot: &str) {
    let tasks = tasks::load(&hub.store, bot);
    sources::forget_requests(hub, &tasks);
    worktree::leave(None, &tasks);
    plain::forget_folders(&tasks);
    plan::forget(&tasks);
    tasks::forget(&hub.store, bot);
    archive::forget(hub, bot);
    hub.work.rings.forget(bot);
}

/// `bot`'s tasks that ended over [`KEEP_MS`] ago leave its box for the archive.
fn age(hub: &Hub, bot: &str) {
    let now = now_ms();
    let aged = tasks::change(hub, bot, |tasks| {
        // An open plan stays until the user starts work from it or ends it.
        let old = |i: &Task| !plan::is_open(i) && i.ended_at.is_some_and(|at| now - at > KEEP_MS);
        if !tasks.iter().any(old) {
            return Ok(());
        }
        let (old, kept): (Vec<Task>, Vec<Task>) = std::mem::take(tasks).into_iter().partition(old);
        // On an error `change` saves nothing: the box stays as it was.
        archive::put(hub, bot, &old, &kept)?;
        *tasks = kept;
        Ok(())
    });
    if let Err(error) = aged {
        host_error!(hub, "couldn't archive a bot's old threads", bot, error = format!("{error:#}"));
    }
}

/// The reports of these tasks of `bot` arrived: the bot's turn for them is over (they reached the user, from the
/// bot or as the chat's own notice), or they went where a routine's or a request's go.
pub fn reported(hub: &Hub, bot: &str, delivered: &[String]) {
    let cleared = tasks::change(hub, bot, |tasks| {
        for task in tasks.iter_mut().filter(|i| delivered.contains(&i.id)) {
            task.report = None;
        }
        Ok(())
    });
    if let Err(error) = cleared {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't save that reports were delivered");
    }
}

/// At host start: old tasks go, and the others pick up where the last process left them.
pub fn restore(hub: &Arc<Hub>) {
    watch::start(hub);
    archive::move_old_past(hub);
    let lives = |bot: &str| hub.store.bot(bot).ok().flatten().is_some_and(|r| !r.deleted);
    let threads = hub.store.thread_bots().unwrap_or_default();
    for thread in threads.iter().filter(|thread| !thread.config.thread_of.as_deref().is_some_and(lives)) {
        if let Err(error) = hub.delete_bot(&thread.config.id) {
            tracing::warn!(thread = %thread.config.id, error = format!("{error:#}"), "couldn't remove a thread");
        }
    }
    align_threads(hub);
    // Every bot with a box, or with a thread bot left to clear away (a group chat isn't the box's).
    let mut bots = tasks::bots(&hub.store);
    bots.extend(
        threads.into_iter().filter(|thread| thread.config.in_box()).filter_map(|thread| thread.config.thread_of),
    );
    bots.sort();
    bots.dedup();
    for bot in &bots {
        if !lives(bot) {
            forget(hub, bot);
        } else if let Err(error) = pick_up(hub, bot) {
            host_error!(hub, "couldn't pick up a bot's work", bot, error = format!("{error:#}"));
        }
    }
    sources::settle_runs(hub);
    worktree::tidy(hub);
    archive::prune(hub);
    archive::look_daily(hub);
}

/// `bot`'s box at host start: its threads resume the turns the last process cut off, a task whose thread can't ends,
/// and the reports that never arrived are sent again.
fn pick_up(hub: &Arc<Hub>, bot: &str) -> Result<()> {
    age(hub, bot);
    let (resumed, failed, undelivered, recheck) = tasks::change(hub, bot, |tasks| {
        let recheck = worktree::recheck(tasks);
        // A request lived in the last process (its notices already say it was interrupted): it is never replayed.
        tasks.retain(|i| i.status.ended() || !matches!(i.source, Source::Request { .. }));
        // A thread's actor resumes the turn the last process cut off, or takes over the agent it left running (in
        // the background, which the task waits on); when it won't, nothing of the thread runs.
        let (resumed, cut_off): (Vec<String>, Vec<String>) =
            tasks.iter().filter(|i| i.status == Status::Working).filter_map(|i| i.thread.clone()).partition(|thread| {
                crate::agent::bot::resumable(&hub.store, thread) || crate::agent::shim::left_running(&hub.store, thread)
            });
        // The reports that never arrived, before this start's own are added.
        let undelivered: Vec<Task> = tasks.iter().filter(|i| i.report.is_some()).cloned().collect();
        let failed: Vec<Over> = cut_off
            .iter()
            .filter_map(|thread| end_claimed(tasks, thread, Outcome::Failed(Failure::Restart, CUT_OFF.into())))
            .collect();
        Ok((resumed, failed, undelivered, recheck))
    })?;
    for (task, kept) in recheck {
        let owner = bot.to_owned();
        worktree::settle_then(hub, bot, &task, kept, None, move |hub| dispatch(hub, &owner));
    }
    for thread in resumed {
        if let Ok(Some(row)) = hub.store.bot(&thread) {
            sources::resumed(hub, &row.config);
            hub.spawn_bot(row.config.clone());
            ask_again(hub, bot, &row.config);
        }
    }
    for over in failed {
        let id = over.0.id.clone();
        let seq = hub.work.reopen_seq(&id);
        close(hub, bot, &id, over, seq, |_| {});
    }
    for task in &undelivered {
        deliver(hub, bot, task);
    }
    dispatch(hub, bot);
    Ok(())
}

/// Thread `cfg` of `bot` was asked for its report before the host restarted, and no turn of it resumes: the request
/// may have gone with the last process (a message queued then fails), so it is asked again, its deadline from now.
fn ask_again(hub: &Arc<Hub>, bot: &str, cfg: &BotConfig) {
    let asked = tasks::change(hub, bot, |tasks| {
        let task = tasks::of_thread_mut(tasks, &cfg.id);
        let Some(task) = task.filter(|task| task.settling.is_some()) else { return Ok(false) };
        if crate::agent::bot::resumable(&hub.store, &cfg.id) || thread::unheard(&hub.store, &cfg.id) {
            return Ok(false);
        }
        let why = task.settling.map_or(SettleWhy::Invalid, |s| s.why);
        task.settling = Some(Settling::now(why));
        Ok(ask_for_report(hub, cfg, why))
    });
    if let Err(error) = asked {
        host_error!(hub, "couldn't ask a thread for its report again", thread = %cfg.id, error = format!("{error:#}"));
    }
}

/// `threadEntries`: a thread's transcript, newest `limit`, for its details. `bot` must be the thread's own.
pub fn entries(hub: &Hub, bot: &str, id: &str, limit: i64) -> Result<Value> {
    // A thread that ended over a week ago is parked, its task in the archive.
    let cfg = archive::thread(&hub.store, bot, id).ok_or_else(|| anyhow!("unknown thread"))?;
    // What it works on, else what it worked on last.
    let mut worked: Vec<Task> =
        tasks::load(&hub.store, bot).into_iter().filter(|i| i.thread.as_deref() == Some(id)).collect();
    if worked.is_empty() {
        worked.extend(archive::last_of(&hub.store, bot, id));
    }
    worked.sort_by_key(|i| (i.status.ended(), i.started_at));
    let task = worked.iter().find(|i| !i.status.ended()).or(worked.last()).ok_or_else(|| anyhow!("unknown thread"))?;
    Ok(json!({
        "thread": {"id": cfg.id, "title": task.title, "status": task.status, "startedAt": task.started_at,
                 "endedAt": task.ended_at},
        "entries": hub.store.history(id, i64::MAX, limit)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_host_start_a_task_ended_over_a_week_ago_leaves_the_box_for_the_archive() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        let (now, day) = (now_ms(), 24 * 60 * 60 * 1000);
        let ended = |id: &str, ago: i64| {
            json!({"id": id, "title": id, "brief": "x", "status": "done", "order": 0, "createdAt": 0,
                "endedAt": now - ago * day})
        };
        let tasks = json!([ended("old", 8), ended("new", 1)]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");

        pick_up(&hub, "b1").expect("picked up");
        let ids = |tasks: Vec<Task>| tasks.into_iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(tasks::load(&hub.store, "b1")), ["new"]);
        assert_eq!(ids(archive::recent(&hub.store, "b1", 0, 10)), ["old"]);
    }

    #[test]
    fn a_threads_approvals_follow_its_bots_when_they_change_and_at_host_start() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        let box_ = json!([{"id": "a", "title": "a", "brief": "x", "status": "working", "order": 0, "createdAt": 0,
            "thread": "thread-1"}]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &box_.to_string()).expect("saved");
        let approvals = || {
            let row = hub.store.bot("thread-1").expect("read").expect("a thread").config;
            row.mode
        };

        let bypass = BotConfig { mode: Some("bypassPermissions".into()), ..cfg.clone() };
        hub.store.save_bot(&bypass).expect("saved");
        bot_changed(&hub, &bypass);
        assert_eq!(approvals().as_deref(), Some("bypassPermissions"));

        // Two changes at once: the one saved last reaches the threads, whichever caller gets here last.
        hub.store.save_bot(&cfg).expect("saved");
        bot_changed(&hub, &bypass);
        assert_eq!(approvals(), None, "the bot as saved, not the caller's copy");

        // A change the last host process didn't pass on reaches the thread before it resumes.
        let plan = BotConfig { mode: Some("plan".into()), ..cfg };
        hub.store.save_bot(&plan).expect("saved");
        align_threads(&hub);
        assert_eq!(approvals().as_deref(), Some("plan"));
    }

    #[test]
    fn a_threads_memory_switches_follow_its_bots() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { harness_memory: true, ..bot("b1", "Mika", "/tmp") };
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        let off = BotConfig { codync_memory: false, remember_person: false, ..cfg };
        hub.store.save_bot(&off).expect("saved");
        bot_changed(&hub, &off);
        let row = hub.store.bot("thread-1").expect("read").expect("a thread").config;
        assert!(!crate::chat::memory::on(&row), "Codync's memory went off for the thread too");
        assert!(!row.remember_person);
    }

    #[test]
    fn a_threads_compaction_follows_its_bots() {
        use crate::chat::calls::context::tests::{bot, hub};
        use codync_mem::compaction::Threshold;
        let hub = hub();
        let cfg = BotConfig { compaction: Threshold::Tokens(300_000), ..bot("b1", "Mika", "/tmp") };
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        let compaction = || hub.store.bot("thread-1").expect("read").expect("a thread").config.compaction;

        let auto = BotConfig { compaction: Threshold::default(), ..cfg.clone() };
        hub.store.save_bot(&auto).expect("saved");
        bot_changed(&hub, &auto);
        assert_eq!(compaction(), Threshold::default());

        hub.store.save_bot(&cfg).expect("saved");
        align_threads(&hub);
        assert_eq!(compaction(), Threshold::Tokens(300_000), "at host start too");
    }

    fn working(id: &str, thread: &str) -> Task {
        serde_json::from_value(json!({
            "id": id, "title": id, "brief": "x", "status": "working", "order": 5, "thread": thread, "createdAt": 0,
            "startedAt": 1, "hops": 2,
        }))
        .expect("a task")
    }

    /// The close chain must carry the real task id, not the thread id: `settle_then_guarded` matches it against
    /// `Task.id` to persist the worktree's result, and a thread id can differ from the task it worked on.
    #[tokio::test]
    async fn a_stopped_tasks_worktree_result_is_saved_under_its_real_task_id() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved");
        hub.store
            .save_bot(&BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") })
            .expect("saved thread");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let _rx = hub.attach_bot_for_test(&thread_id);
        let _timer = inject_stop_timer(&hub);
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        std::fs::create_dir_all(&path).expect("a worktree to settle");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let mut row =
            serde_json::to_value(Task { settling: Some(late), ..working(&task_id, &thread_id) }).expect("row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");

        overdue(&hub, &bot_id, &thread_id);
        assert!(stop_held(&hub, &thread_id), "the close waits for the stop receipt");
        stop_reported(&hub, &thread_id);
        wait_for_settled_worktree(&hub, &thread_id, &path).await;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let rows = tasks::load(&hub.store, &bot_id);
            let saved = rows.iter().find(|row| row.id == task_id).expect("the task");
            if saved.worktree.as_ref().is_some_and(|w| w.left != worktree::Left::Settling) {
                assert_eq!(saved.status, Status::Failed, "the task ended at the hard cap");
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "the worktree result never reached Task.id");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let raw = hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("work.<bot>");
        println!("WORK_KV_SNAPSHOT real-task-id settled {bot_id} {raw}");
        assert!(hub.work.reopen.locked().is_empty(), "the close released its generation entry");
    }

    #[test]
    fn a_task_ends_as_its_threads_turn_did() {
        let mut tasks = [working("a", "t1"), working("b", "t2"), working("c", "t3")];
        let done = end(&mut tasks, "t1", Outcome::Done(Some(" All green. ".into()))).expect("ended");
        assert_eq!((done.status, done.result.as_deref(), done.failure), (Status::Done, Some("All green."), None));
        let report = done.report.expect("a report for its bot");
        assert_eq!((report.task.as_str(), report.outcome, report.hops), ("a", Ok("All green.".into()), 2));

        let silent = end(&mut tasks, "t2", Outcome::Done(None)).expect("ended");
        assert_eq!((silent.status, silent.failure), (Status::Failed, Some(Failure::NoReport)));
        assert_eq!(silent.report.expect("a report").outcome, Err("it ended without a report".into()));

        let stopped = end(&mut tasks, "t3", Outcome::Stopped).expect("ended");
        assert!(stopped.status == Status::Stopped && stopped.report.is_none(), "the user knows");
        assert!(end(&mut tasks, "t3", Outcome::Stopped).is_none(), "its thread has no task any more");
        assert_eq!(json!(Failure::EndedEarly), "ended_early");
    }

    #[test]
    fn a_report_that_only_points_back_starts_with_what_the_round_said() {
        let said = "The build passed: 412 tests, 0 failures, artifacts in dist/.".to_owned();
        let asked = Some(Settling::now(SettleWhy::BackgroundEnded));
        let mut tasks =
            [Task { progress: Some(said.clone()), settling: asked, ..working("a", "t1") }, working("b", "t2")];
        let done = end(&mut tasks, "t1", Outcome::Done(Some("See above.".into()))).expect("ended");
        assert_eq!(done.result.as_deref(), Some(format!("{said}\n\nSee above.").as_str()));
        assert_eq!(finished_properties(&done, None)["progressJoined"], true);
        // A short report the thread gave by itself, unasked, is its own.
        let mut tasks = [Task { progress: Some(said.clone()), ..working("a", "t1") }];
        let done = end(&mut tasks, "t1", Outcome::Done(Some("All green.".into()))).expect("ended");
        assert_eq!(done.result.as_deref(), Some("All green."));
        // A report that stands alone stays as it is.
        let long = "x".repeat(POINTER_MAX);
        let mut tasks = [Task { progress: Some(said.clone()), ..working("a", "t1") }];
        let done = end(&mut tasks, "t1", Outcome::Done(Some(long.clone()))).expect("ended");
        assert_eq!((done.result, done.progress), (Some(long), None));
        // Asked and silent: it fails, with what it said along the way.
        let mut tasks = [Task { progress: Some(said.clone()), ..working("a", "t1") }];
        let silent = end(&mut tasks, "t1", Outcome::Done(None)).expect("ended");
        assert_eq!((silent.status, silent.failure), (Status::Failed, Some(Failure::NoReport)));
        assert!(silent.result.is_some_and(|r| r.ends_with(&said)));
    }

    /// A thread with nothing to report is asked for it at once, not at its idle stop; a turn that leaves work running
    /// waits on it instead; asked and silent again, its task fails with what it said along the way.
    #[tokio::test]
    async fn a_turn_with_nothing_to_report_is_asked_for_it_once_then_fails() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        // The bot's own turn runs, so the dispatcher starts nothing here.
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        put_working_for_test(&hub.store, "b1", "thread-1");
        let task = || tasks::load(&hub.store, "b1").remove(0);

        finished(&hub, &thread, Outcome::Done(None));
        assert_eq!((task().status, task().settling.map(|s| s.why)), (Status::Working, Some(SettleWhy::NoText)));
        let asked = hub.store.history("thread-1", i64::MAX, 10).expect("its transcript");
        assert!(
            asked
                .iter()
                .any(|e| e.data["from"] == "host" && e.data["text"].as_str().is_some_and(|t| t.contains("report")))
        );
        // Asked again for nothing new: once only.
        settle(&hub, &thread, SettleWhy::Invalid);
        assert_eq!(task().settling.map(|s| s.why), Some(SettleWhy::NoText));

        let said = "Started the release build; it takes about 20 minutes.".to_owned();
        assert!(finished(&hub, &thread, Outcome::Waiting { text: Some(said.clone()) }), "it waits on that work");
        assert_eq!((task().settling, task().progress), (None, Some(said.clone())));

        finished(&hub, &thread, Outcome::Done(None));
        assert!(task().settling.is_some(), "the work ended without a word: asked again");
        finished(&hub, &thread, Outcome::Done(None));
        let failed = task();
        assert_eq!((failed.status, failed.failure), (Status::Failed, Some(Failure::NoReport)));
        assert!(failed.result.is_some_and(|r| r.contains(&said)));
    }

    #[tokio::test]
    async fn a_report_asked_for_and_not_given_in_time_fails_its_task() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        let late = Settling { at: now_ms() - phase::SETTLE_DEADLINE_MS, why: SettleWhy::BackgroundEnded };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        overdue(&hub, "b1", "thread-1");
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Working, "its turn is writing the report");
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::NeedsYou;
            rt.started_at = Some(now_ms());
        });
        overdue(&hub, "b1", "thread-1");
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Working, "it waits on the user");
        hub.set_runtime("thread-1", |rt| rt.status = crate::hub::BotStatus::Idle);
        overdue(&hub, "b1", "thread-1");
        let failed = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((failed.status, failed.failure), (Status::Failed, Some(Failure::NoReport)));
    }

    #[tokio::test]
    async fn a_request_that_never_reports_fails_back_to_its_asking_bot() {
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::chat::team::no_reply;
        let hub = hub();
        let sender = bot("b2", "Sender", "/tmp");
        let recipient = bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&sender).expect("sender saved");
        hub.store.save_bot(&recipient).expect("recipient saved");
        let mut rx = hub.attach_bot_for_test("b1");
        hub.team.start_turn("b2", crate::chat::team::Turn::Chat(0));
        hub.set_runtime("b2", |rt| rt.status = crate::hub::BotStatus::Working);
        let sent = crate::chat::team::call_async(
            &hub,
            "b2",
            "b2",
            "message_bot",
            &json!({"botId": "b1", "message": "please report"}),
        )
        .await
        .expect("request sent");
        let request_id = sent["requestId"].as_str().expect("request id").to_owned();
        let Cmd::BotRequest(request) = rx.try_recv().expect("the recipient's box got the request") else {
            panic!("expected a bot request");
        };
        hub.work.requests.locked().insert("i1".to_owned(), request);
        assert!(!request_id.is_empty(), "a real request id");
        let task = Task {
            source: Source::Request { id: Some("b2".into()) },
            settling: Some(Settling { at: now_ms() - phase::SETTLE_DEADLINE_MS, why: SettleWhy::NoText }),
            ..working("i1", "thread-1")
        };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        assert_eq!(hub.work.requests.locked().len(), 1, "one real request is queued under its request id");
        overdue(&hub, "b1", "thread-1");
        let done = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((done.status, done.failure), (Status::Failed, Some(Failure::NoReport)));
        assert!(hub.work.requests.locked().is_empty(), "the asking bot's request is settled");
        let replies = hub.store.history("b2", i64::MAX, 10).expect("sender's chat");
        assert!(
            replies.iter().any(|e| e.data["delegationId"] == request_id),
            "the asking bot's exchange notice is in its own chat"
        );
        let failed = replies
            .iter()
            .find(|e| e.data["delegationId"] == request_id && e.data["status"] == "failed")
            .expect("a failure notice in the asking bot's chat");
        assert!(
            failed.data["text"].as_str().is_some_and(|t| t.contains(&no_reply::no_text().to_string())),
            "the asking bot hears it got no report, not the thread's own chat"
        );
        assert!(
            hub.store.history("thread-1", i64::MAX, 10).expect("thread chat").iter().all(|e| e.data["from"] != "host"
                || !e.data["text"].as_str().is_some_and(|t| t.contains("message_bot request"))),
            "no request failure is misrouted into the thread's chat"
        );
    }

    #[tokio::test]
    async fn a_hard_capped_report_stops_its_running_turn_before_closing() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        overdue(&hub, "b1", "thread-1");
        assert!(
            matches!(rx.try_recv(), Ok(Cmd::Stop)),
            "the running actor is stopped before its worktree can be cleaned up"
        );
    }

    /// A hard-capped turn is asked to stop, but its worktree must wait until the actor says the turn is over: the
    /// stop is asynchronous and its `CANCEL_GRACE` can still be using the worktree.
    #[tokio::test]
    async fn a_hard_capped_report_waits_for_the_stop_before_anything_is_closed() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

        overdue(&hub, "b1", "thread-1");
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)), "the actor is asked to stop");
        assert!(stop_held(&hub, "thread-1"), "its close waits for the stop to finish");
        let boxed = tasks::load(&hub.store, "b1");
        assert_eq!(boxed.len(), 1, "the task stays until its running turn gives the worktree back");

        stop_reported(&hub, "thread-1");
        assert!(!stop_held(&hub, "thread-1"), "the turn's end released the close");
        let ended = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::NoReport)));
    }

    #[tokio::test]
    async fn a_stop_that_never_reports_back_is_closed_by_the_timeout() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

        overdue(&hub, "b1", "thread-1");
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)));
        assert!(stop_held(&hub, "thread-1"));
        expire_stop(&hub, "thread-1");
        take_timed_out_stops(&hub);
        assert!(!stop_held(&hub, "thread-1"), "a lost stop receipt cannot hold a task forever");
        let ended = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::NoReport)));
    }

    /// The real thread stop path ends a turn through `work::finished`, not `work::turn_over`: a close held while
    /// `overdue` stops the actor must be released there as soon as the task is gone.
    #[tokio::test]
    async fn a_thread_turn_ending_after_overdue_releases_the_close_through_finished() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

        overdue(&hub, "b1", "thread-1");
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)), "the actor is asked to stop");
        assert!(stop_held(&hub, "thread-1"), "the close waits for the real turn end");
        assert_eq!(tasks::load(&hub.store, "b1").len(), 1, "the task stays while stopping");

        let mut events = hub.events.subscribe();
        while events.try_recv().is_ok() {}
        finished(&hub, &thread, Outcome::Stopped);
        assert!(!stop_held(&hub, "thread-1"), "work::finished released the held close");
        let mut bot_events = 0;
        while let Ok(event) = events.try_recv() {
            if event["type"] == "bot" && event["bot"]["id"] == "b1" {
                bot_events += 1;
            }
        }
        assert_eq!(bot_events, 1, "the held close's dispatch is not repeated by work::finished");
        let ended = tasks::load(&hub.store, "b1").remove(0);
        // `overdue` already ended the task as a missing report; the stop only held its worktree back.
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::NoReport)));
    }

    #[tokio::test]
    async fn a_thread_turn_ending_done_or_failed_after_overdue_releases_the_close() {
        use crate::chat::calls::context::tests::{bot, hub};
        for (outcome, status, failure) in [
            (Outcome::Done(Some("all done".into())), Status::Done, None),
            (Outcome::Failed(Failure::Agent, "agent failed".into()), Status::Failed, Some(Failure::Agent)),
        ] {
            let hub = hub();
            hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
            let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
            hub.store.save_bot(&thread).expect("saved");
            hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
            hub.set_runtime("thread-1", |rt| {
                rt.status = crate::hub::BotStatus::Working;
                rt.started_at = Some(now_ms());
            });
            let mut rx = hub.attach_bot_for_test("thread-1");
            let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
            let task = Task { settling: Some(late), ..working("i1", "thread-1") };
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
            overdue(&hub, "b1", "thread-1");
            assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)));
            assert!(stop_held(&hub, "thread-1"));

            finished(&hub, &thread, outcome);
            assert!(!stop_held(&hub, "thread-1"), "every ending outcome releases its close");
            let ended = tasks::load(&hub.store, "b1").remove(0);
            assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::NoReport)));
            let _ = (status, failure);
        }
    }

    /// A user message still waiting in the thread means the task isn't over: `finished` must not release a close
    /// while the turn goes on, nor dispatch a new one.
    #[tokio::test]
    async fn an_unheard_turn_keeps_its_close_held_after_finished() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        overdue(&hub, "b1", "thread-1");
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)));
        assert!(stop_held(&hub, "thread-1"));

        crate::chat::messages::save(&hub, &thread, json!({"text": "one more thing"})).expect("queued message");
        finished(&hub, &thread, Outcome::Stopped);
        assert!(stop_held(&hub, "thread-1"), "a turn that goes on doesn't release the close");
        assert_eq!(tasks::load(&hub.store, "b1").len(), 1, "the task stays");
    }

    /// A bot's own turn is not a thread's end hook: `work::turn_over` must stay a no-op for `stopping` entries.
    #[tokio::test]
    async fn a_non_thread_turn_over_does_not_take_a_threads_close() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        overdue(&hub, "b1", "thread-1");
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)));
        assert!(stop_held(&hub, "thread-1"));

        turn_over(&hub, "b1", true);
        assert!(stop_held(&hub, "thread-1"), "another bot's turn end cannot close this thread's work");
    }

    /// The 20s fallback must be its own timer: no `watch::look` sweep, no test handle for the receipt. The clock is
    /// injected because Tokio's paused clock isn't shared by `Handle::spawn` in this version; production still
    /// sleeps `STOP_CLOSE_TIMEOUT` on a real Tokio task.
    #[tokio::test]
    async fn a_lost_stop_receipt_is_closed_by_its_own_timeout_without_the_watchdog() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let timer = inject_stop_timer(&hub);
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

        overdue(&hub, "b1", "thread-1");
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)));
        assert!(stop_held(&hub, "thread-1"));
        let (thread, id) = timer.recv_timeout(Duration::from_secs(1)).expect("a scheduled 20s timeout");
        assert_eq!(thread, "thread-1");
        assert!(stop_held(&hub, "thread-1"), "the fallback has not fired yet");

        fire_stop_timeout(&hub, &thread, id);
        assert!(!stop_held(&hub, "thread-1"), "its own timeout released the close without watch::look");
        let ended = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::NoReport)));
    }

    /// A replaced close must not be closed by the old entry's timer: identity, not position, owns the timer.
    #[tokio::test]
    async fn a_replaced_stops_timer_does_not_close_the_new_pending_entry() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime("thread-1", |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test("thread-1");
        let timer = inject_stop_timer(&hub);
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        hub.store
            .kv_set(
                &format!("{}b1", tasks::PREFIX),
                &json!([Task { settling: Some(late), ..working("i1", "thread-1") }]).to_string(),
            )
            .expect("saved");
        overdue(&hub, "b1", "thread-1");
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)));
        let (_, old_id) = timer.recv_timeout(Duration::from_secs(1)).expect("the first timer");

        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        hub.store
            .kv_set(
                &format!("{}b1", tasks::PREFIX),
                &json!([Task { settling: Some(late), ..working("i2", "thread-1") }]).to_string(),
            )
            .expect("replaced");
        overdue(&hub, "b1", "thread-1");
        // Closing the replaced end also tells the actor its old task is over: find the stop among the commands.
        let mut stopped = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, Cmd::Stop) {
                stopped = true;
                break;
            }
        }
        assert!(stopped, "the actor is asked to stop again");
        let (_, new_id) = timer.recv_timeout(Duration::from_secs(1)).expect("the replacement's timer");
        assert_ne!(old_id, new_id, "each held close carries its own identity");
        assert!(stop_held(&hub, "thread-1"));

        fire_stop_timeout(&hub, "thread-1", old_id);
        assert!(stop_held(&hub, "thread-1"), "the old timer must not touch the replacement");

        fire_stop_timeout(&hub, "thread-1", new_id);
        assert!(!stop_held(&hub, "thread-1"), "the replacement's own timeout closes it");
    }

    /// A stop whose `finished` kept its close because a user message waited must not settle the worktree while the
    /// continued turn still uses it. The real timeout entry, not a test shortcut, makes the decision.
    #[tokio::test]
    async fn an_unheard_turn_keeps_its_worktree_when_the_stop_timeout_fires() {
        let (hub, bot_id, (thread_id, id), path) = unread_stop_with_worktree();

        // Real timeout entry: it must re-check the continued turn before anything touches the worktree.
        fire_stop_timeout(&hub, &thread_id, id);
        // `settle_then` runs on a spawned task: give the broken code time to reach the filesystem.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(path.exists(), "a continued turn's worktree must not be settled by the timeout");
        assert_eq!(tasks::load(&hub.store, &bot_id).len(), 1, "the task still owns the worktree");
    }

    /// The actor can end its turn after the `Cmd::Stop` send but before the close is registered: `finished` then
    /// cannot find the pending close to guard, so the 20s timeout settles a worktree the waiting message still uses.
    /// The test hook fires `finished` at exactly that boundary through the real `overdue` entry.
    #[tokio::test]
    async fn a_finished_racing_the_stop_send_keeps_the_continued_turns_worktree() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let _rx = hub.attach_bot_for_test(&thread_id);
        let timer = inject_stop_timer(&hub);
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        std::fs::create_dir_all(&path).expect("a worktree to protect");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let mut row =
            serde_json::to_value(Task { settling: Some(late), ..working(&task_id, &thread_id) }).expect("a task row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");
        crate::chat::messages::save(&hub, &thread, json!({"text": "one more thing"})).expect("unread message");

        let racing_hub = Arc::clone(&hub);
        let racing_thread = thread.clone();
        *hub.work.stop_race.locked() = Some(Box::new(move || {
            finished(&racing_hub, &racing_thread, Outcome::Stopped);
        }));

        overdue(&hub, &bot_id, &thread_id);
        let id = {
            let stopping = hub.work.stopping.locked();
            let pending = stopping.get(&thread_id).expect("the stop's close is held for the continued turn");
            assert!(pending.guarded, "finished must find the pending close and guard it");
            pending.id
        };

        fire_stop_timeout(&hub, &thread_id, id);
        // `settle_then` runs on a spawned task: a guard that misses removes the close on the send and settles the
        // worktree afterwards. Watch the three outcomes for a bounded two seconds instead of sleeping once: the
        // first poll sees a removed close, and a settled worktree or cleared row fails on the poll that sees it.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            assert!(path.exists(), "the continued turn's worktree was settled by the racing stop");
            assert!(stop_held(&hub, &thread_id), "the guarded close waits for the continued turn");
            assert_eq!(tasks::load(&hub.store, &bot_id).len(), 1, "the task still owns its worktree");
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _timer = timer;
    }

    /// Sets up the real unread-message + pending-close sequence with a fake worktree for a test to fire either
    /// timeout entry. Each call uses its own bot, thread, task and worktree folder so parallel tests cannot delete
    /// one another's folders. Returns the hub, owner bot, scheduled timer (thread, id), and worktree folder.
    fn unread_stop_with_worktree() -> (Arc<Hub>, String, (String, u64), std::path::PathBuf) {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let bot_id = format!("b-{tag}");
        let thread_id = format!("thread-{tag}");
        let task_id = format!("i-{tag}");
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test(&thread_id);
        let timer = inject_stop_timer(&hub);
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        std::fs::create_dir_all(&path).expect("a worktree to protect");
        let task = Task { settling: Some(late), ..working(&task_id, &thread_id) };
        let mut row = serde_json::to_value(&task).expect("a task row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");

        overdue(&hub, &bot_id, &thread_id);
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)), "the actor is asked to stop");
        assert!(stop_held(&hub, &thread_id));
        crate::chat::messages::save(&hub, &thread, json!({"text": "one more thing"})).expect("unread message");
        finished(&hub, &thread, Outcome::Stopped);
        assert!(stop_held(&hub, &thread_id), "finished kept the close for the continued turn");
        assert!(thread::unheard(&hub.store, &thread_id), "the message is still unheard");
        hub.set_runtime(&thread_id, |rt| rt.started_at = Some(now_ms()));
        let identity = timer.recv_timeout(Duration::from_secs(1)).expect("a scheduled 20s timeout");
        assert_eq!(identity.0, thread_id);
        (hub, bot_id, identity, path)
    }

    async fn wait_for_settled_worktree(hub: &Hub, thread: &str, path: &std::path::Path) {
        let budget = if cfg!(windows) { Duration::from_secs(30) } else { Duration::from_secs(5) };
        let deadline = tokio::time::Instant::now() + budget;
        loop {
            if !path.exists() && !stop_held(hub, thread) {
                tokio::task::yield_now().await;
                return;
            }
            assert!(tokio::time::Instant::now() < deadline, "the worktree was not settled within {budget:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// A message that reopens a task after a close's generation check but before it settles must keep the
    /// worktree. The hook sits on the real `close` path, after the caller's check, and calls the real
    /// `thread::message` → `thread::send` → `reopen` path: it is not a detached signal or a sleep.
    fn ended_task_with_worktree(
        tag: &str,
        body: Option<&str>,
    ) -> (Arc<Hub>, BotConfig, String, String, std::path::PathBuf, tokio::sync::mpsc::UnboundedReceiver<Cmd>) {
        use crate::chat::calls::context::tests::{bot, hub};
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let rx = hub.attach_bot_for_test(&thread_id);
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        std::fs::create_dir_all(&path).expect("a worktree to protect");
        if let Some(body) = body {
            std::fs::write(path.join("note.txt"), body).expect("a file to protect");
        }
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let mut row =
            serde_json::to_value(Task { settling: Some(late), ..working(&task_id, &thread_id) }).expect("a task row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");
        let _timer = inject_stop_timer(&hub);
        (hub, thread, bot_id, task_id, path, rx)
    }

    /// A close for task A waits for its stop receipt. A message reopening unrelated task B must not invalidate A's
    /// close: A ends, reports and dispatches, and its worktree settles.
    #[tokio::test]
    async fn a_reopen_of_an_unrelated_task_does_not_keep_an_others_worktree() {
        use crate::chat::calls::context::tests::bot;
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (hub, thread_a, bot_id, task_a, path_a, _rx) = ended_task_with_worktree(&tag, None);

        // A task B in the same bot's box, waiting to be reopened by a message while A's close waits.
        let thread_b = format!("thread-b-{tag}");
        let task_b = format!("i-b-{tag}");
        hub.store
            .save_bot(&BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_b, "Mika", "/tmp") })
            .expect("saved B");
        let done =
            serde_json::to_value(Task { status: Status::Done, ..working(&task_b, &thread_b) }).expect("a done task");
        let mut rows: Vec<Value> =
            serde_json::from_str(&hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("the box"))
                .expect("rows");
        rows.push(done);
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!(rows).to_string()).expect("saved B");

        overdue(&hub, &bot_id, &thread_a.id);
        let identity = {
            let stopping = hub.work.stopping.locked();
            let pending = stopping.get(&thread_a.id).expect("A's close is held");
            (thread_a.id.clone(), pending.id)
        };
        let before_a = hub.work.reopen_generation(&task_a);
        let before_b = hub.work.reopen_generation(&task_b);
        message(&hub, &bot_id, &task_b, "please continue", &[], &format!("reopen-b-{tag}")).expect("reopens B");
        assert!(hub.work.reopen_generation(&task_a) == before_a, "A's generation is untouched");
        assert!(hub.work.reopen_generation(&task_b) > before_b, "only B's generation moves");

        // A's stop receipt arrived with no continued turn: its close must be free to settle.
        if let Some(entry) = hub.store.queued_messages(&thread_a.id).expect("messages").first() {
            let mut data = entry.data.clone();
            data["status"] = "sent".into();
            hub.set_entry(&entry.id, &data);
        }
        hub.set_runtime(&thread_a.id, |rt| rt.started_at = None);
        fire_stop_timeout(&hub, &identity.0, identity.1);
        wait_for_settled_worktree(&hub, &thread_a.id, &path_a).await;
        assert!(!path_a.exists(), "unrelated B must not keep A's worktree");
        let ended =
            tasks::load(&hub.store, &bot_id).into_iter().find(|task| task.id == task_a).expect("A still in its box");
        assert_eq!(ended.status, Status::Failed, "A ended at its timeout");
        assert!(ended.report.is_some(), "A's report was dispatched");
        let raw = hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("persisted work.<bot>");
        let persisted: Value = serde_json::from_str(&raw).expect("valid task json");
        println!("WORK_KV_SNAPSHOT unrelated {bot_id} {raw}");
        let saved_a = persisted.as_array().expect("rows").iter().find(|row| row["id"] == task_a).expect("A saved");
        assert_ne!(saved_a["worktree"]["left"], "inUse", "A's persisted worktree settled");
        assert_eq!(saved_a["status"], "failed", "A's persisted status ended");
    }

    /// A task's worktree is in its settle window: a reopen that lands after the guard check but before the
    /// destructive steps must leave the folder, its shared-link files and the persisted `working` row intact.
    #[tokio::test]
    async fn a_reopen_during_settle_keeps_shared_links_and_the_worktree() {
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (hub, thread, bot_id, task_id, path, _rx) =
            ended_task_with_worktree(&format!("link-{tag}"), Some("linked content"));
        let link = path.join(".worktreeinclude");
        std::fs::write(&link, "keep-me\n").expect("a shared link marker");

        overdue(&hub, &bot_id, &thread.id);
        let identity = {
            let stopping = hub.work.stopping.locked();
            let pending = stopping.get(&thread.id).expect("the close is held");
            (thread.id.clone(), pending.id)
        };
        let racing_hub = Arc::clone(&hub);
        let racing_bot = bot_id.clone();
        let racing_task = task_id.clone();
        *hub.work.settle_race.locked() = Some(Box::new(move || {
            message(&racing_hub, &racing_bot, &racing_task, "one more thing", &[], &format!("link-reopen-{tag}"))
                .expect("the reopening message is sent");
        }));

        fire_stop_timeout(&hub, &identity.0, identity.1);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(path.exists(), "a reopen during settle keeps the worktree");
        assert!(path.join("note.txt").exists(), "its files stay");
        assert!(link.exists(), "its shared links stay");
        let live = tasks::load(&hub.store, &bot_id);
        let task = live.iter().find(|task| task.id == task_id).expect("the reopened task");
        assert_eq!(task.status, Status::Working, "the task is working again");
        assert_eq!(task.worktree.as_ref().map(|w| w.left), Some(worktree::Left::InUse), "its worktree is in use");
        let raw = hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("persisted work.<bot> row");
        let persisted: Value = serde_json::from_str(&raw).expect("valid task json");
        println!("WORK_KV_SNAPSHOT shared-link {bot_id} {raw}");
        let saved = persisted.as_array().expect("rows").iter().find(|row| row["id"] == task_id).expect("saved task");
        assert_eq!(saved["status"], "working", "the persisted task is working");
        assert_eq!(saved["worktree"]["left"], "inUse", "the persisted worktree is in use");
    }

    #[tokio::test]
    async fn a_reopen_between_the_close_check_and_settle_keeps_the_worktree() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let _rx = hub.attach_bot_for_test(&thread_id);
        let timer = inject_stop_timer(&hub);
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        std::fs::create_dir_all(&path).expect("a worktree to protect");
        std::fs::write(path.join("note.txt"), "a reopened turn still needs this").expect("a file to protect");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let mut row =
            serde_json::to_value(Task { settling: Some(late), ..working(&task_id, &thread_id) }).expect("a task row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");

        overdue(&hub, &bot_id, &thread_id);
        let (thread_id, id) = {
            let stopping = hub.work.stopping.locked();
            let pending = stopping.get(&thread_id).expect("the stop's close is held");
            (thread_id.clone(), pending.id)
        };

        let racing_hub = Arc::clone(&hub);
        let racing_bot = bot_id.clone();
        let racing_id = task_id.clone();
        *hub.work.close_race.locked() = Some(Box::new(move || {
            message(&racing_hub, &racing_bot, &racing_id, "one more thing", &[], &format!("n-{racing_id}"))
                .expect("the reopening message is sent");
        }));

        fire_stop_timeout(&hub, &thread_id, id);
        // Give a broken close time to reach the filesystem; a fixed one keeps the worktree and its file.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(path.exists(), "a reopen after the close check must keep the worktree");
        assert!(path.join("note.txt").exists(), "the reopened turn's file must not be deleted");
        let tasks = tasks::load(&hub.store, &bot_id);
        assert_eq!(tasks.len(), 1, "the task is reopened, not dropped");
        assert_eq!(tasks[0].status, Status::Working, "the task is working again");
        let raw = hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("persisted work.<bot> row");
        let persisted: Value = serde_json::from_str(&raw).expect("valid task json");
        println!("WORK_KV_SNAPSHOT reopen {bot_id} {raw}");
        assert_eq!(persisted[0]["status"], "working", "the persisted task is working again");
        assert_eq!(persisted[0]["worktree"]["left"], "inUse", "the reopened worktree is still in use");
        let _timer = timer;
    }

    /// Parallel tests that hold and release pending closes must not share a worktree folder: the cleanup side of
    /// one test may delete the folder another is still asserting on.
    #[tokio::test]
    async fn parallel_stop_tests_do_not_delete_each_others_worktrees() {
        let mut handles = Vec::new();
        for index in 0..4 {
            handles.push(tokio::spawn(async move {
                let (hub, _bot_id, (thread_id, id), path) = unread_stop_with_worktree();
                if index < 2 {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    assert!(path.exists(), "caller {index}: another test deleted this worktree");
                    assert!(stop_held(&hub, &thread_id), "caller {index}: another test closed this stop");
                } else {
                    // Remove the unread message and running turn so this caller's own timeout settles its worktree.
                    if let Some(entry) = hub.store.queued_messages(&thread_id).expect("messages").first() {
                        let mut data = entry.data.clone();
                        data["status"] = "sent".into();
                        hub.set_entry(&entry.id, &data);
                    }
                    hub.set_runtime(&thread_id, |rt| rt.started_at = None);
                    fire_stop_timeout(&hub, &thread_id, id);
                    wait_for_settled_worktree(&hub, &thread_id, &path).await;
                    assert!(!path.exists(), "caller {index}: its own worktree is settled");
                }
            }));
        }
        for handle in handles {
            handle.await.expect("no test panicked");
        }
    }

    /// The watchdog's timeout sweep must apply the same guard as the independent timer.
    #[tokio::test]
    async fn an_unheard_turn_keeps_its_worktree_when_the_stop_sweep_runs() {
        let (hub, bot_id, (thread_id, _), path) = unread_stop_with_worktree();
        expire_stop(&hub, &thread_id);
        take_timed_out_stops(&hub);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(path.exists(), "the watchdog's sweep must not settle a continued turn's worktree");
        assert_eq!(tasks::load(&hub.store, &bot_id).len(), 1, "the task still owns the worktree");
        assert!(stop_held(&hub, &thread_id), "the close waits for the continued turn");
    }

    /// The retries are bounded: after the last one the actor is stopped and cleanup proceeds, so a stream of
    /// messages can't hold a worktree forever.
    #[tokio::test]
    async fn a_continued_turn_cannot_hold_the_worktree_forever() {
        let (hub, _bot_id, (thread_id, mut id), path) = unread_stop_with_worktree();
        for attempt in 0..STOP_CLOSE_RETRIES {
            fire_stop_timeout(&hub, &thread_id, id);
            assert!(path.exists(), "retry {attempt}: the worktree is still guarded");
            assert!(stop_held(&hub, &thread_id), "retry {attempt}: a new deadline is pending");
            let next = pending_stop_id(&hub, &thread_id).expect("a rescheduled deadline");
            assert_ne!(next, id, "each retry carries a fresh identity");
            id = next;
        }
        fire_stop_timeout(&hub, &thread_id, id);
        wait_for_settled_worktree(&hub, &thread_id, &path).await;
        assert!(!path.exists(), "the bounded retries end in cleanup, not a permanent hold");
        assert!(!stop_held(&hub, &thread_id), "the close is released at the cap");
    }

    /// A forced close must not settle the worktree while the stopped actor is still alive in an in-flight tool
    /// write. The gated actor keeps its task running until this test releases it; only then may cleanup proceed.
    #[tokio::test]
    async fn forced_cleanup_waits_for_the_actor_to_exit_before_settling() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved thread");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let (_first_commands, _first_terminate) = hub.attach_gated_bot_for_test(&thread_id);
        let _timer = inject_stop_timer(&hub);
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        std::fs::create_dir_all(&path).expect("a worktree to protect");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let mut row =
            serde_json::to_value(Task { settling: Some(late), ..working(&task_id, &thread_id) }).expect("row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");
        crate::chat::messages::save(&hub, &thread, json!({"text": "one more thing"})).expect("unread message");

        overdue(&hub, &bot_id, &thread_id);
        finished(&hub, &thread, Outcome::Stopped);
        hub.set_runtime(&thread_id, |rt| rt.started_at = Some(now_ms()));
        let mut id = pending_stop_id(&hub, &thread_id).expect("the first held close");
        for attempt in 0..STOP_CLOSE_RETRIES {
            fire_stop_timeout(&hub, &thread_id, id);
            assert!(path.exists(), "retry {attempt}: still held while the actor works");
            id = pending_stop_id(&hub, &thread_id).expect("the rescheduled close");
        }
        // `overdue` already detached the first handle; re-attach a gated actor so the forced stop has one to
        // wait for, standing in for the same actor still busy in its in-flight tool write.
        let (_commands, terminate) = hub.attach_gated_bot_for_test(&thread_id);
        fire_stop_timeout(&hub, &thread_id, id);

        // The actor has been told to shut down but is still alive: cleanup must not touch its worktree.
        let deadline = tokio::time::Instant::now() + Duration::from_millis(400);
        while tokio::time::Instant::now() < deadline {
            assert!(path.exists(), "the forced close settled while the actor still held an in-flight write");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!hub.has_actor(&thread_id), "the actor handle was taken by the forced stop");

        terminate.notify_one();
        wait_for_settled_worktree(&hub, &thread_id, &path).await;
        assert!(!path.exists(), "the worktree settles once the actor is gone");
        let raw = hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("work.<bot>");
        println!("WORK_KV_SNAPSHOT forced-actor-exit {bot_id} {raw}");
        let persisted: Value = serde_json::from_str(&raw).expect("valid task json");
        assert_ne!(persisted[0]["worktree"]["left"], "settling", "the persisted worktree is no longer settling");
    }

    /// An actor that never exits must not pin a worktree: the forced close proceeds at its bounded deadline.
    #[tokio::test]
    async fn forced_cleanup_proceeds_when_the_actor_never_exits() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved thread");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let (_first_commands, _never_notified) = hub.attach_gated_bot_for_test(&thread_id);
        let _timer = inject_stop_timer(&hub);
        shorten_actor_exit_timeout(&hub, Duration::from_millis(150));
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        std::fs::create_dir_all(&path).expect("a worktree to protect");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let mut row =
            serde_json::to_value(Task { settling: Some(late), ..working(&task_id, &thread_id) }).expect("row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");
        crate::chat::messages::save(&hub, &thread, json!({"text": "one more thing"})).expect("unread message");

        overdue(&hub, &bot_id, &thread_id);
        finished(&hub, &thread, Outcome::Stopped);
        hub.set_runtime(&thread_id, |rt| rt.started_at = Some(now_ms()));
        let mut id = pending_stop_id(&hub, &thread_id).expect("the first held close");
        for _ in 0..STOP_CLOSE_RETRIES {
            fire_stop_timeout(&hub, &thread_id, id);
            id = pending_stop_id(&hub, &thread_id).expect("the rescheduled close");
        }
        let (_commands, _gate) = hub.attach_gated_bot_for_test(&thread_id);
        fire_stop_timeout(&hub, &thread_id, id);

        // The actor never signals termination; 150 ms is the shortened deadline, after which cleanup must proceed.
        wait_for_settled_worktree(&hub, &thread_id, &path).await;
        assert!(!path.exists(), "the forced close proceeded at the actor-exit deadline (150 ms)");
    }

    /// No continuation: the timeout still settles the worktree as before, with no extra deadline.
    #[tokio::test]
    async fn a_stop_without_a_continued_turn_is_closed_by_the_timeout() {
        let (hub, bot_id, (thread_id, id), path) = unread_stop_with_worktree();
        let entry = hub.store.queued_messages(&thread_id).expect("read messages").remove(0);
        let mut data = entry.data;
        data["status"] = "sent".into();
        hub.set_entry(&entry.id, &data);
        hub.set_runtime(&thread_id, |rt| rt.started_at = None);
        fire_stop_timeout(&hub, &thread_id, id);
        wait_for_settled_worktree(&hub, &thread_id, &path).await;
        assert!(!path.exists(), "a stopped turn releases its worktree at the timeout");
        assert!(!stop_held(&hub, &thread_id), "no continuation: no reschedule");
        let ended = tasks::load(&hub.store, &bot_id).remove(0);
        assert!(
            ended.worktree.is_none_or(|w| w.left != worktree::Left::InUse),
            "the worktree is no longer held for work"
        );
        let raw = hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("persisted work.<bot> row");
        let persisted: Value = serde_json::from_str(&raw).expect("valid task json");
        println!("WORK_KV_SNAPSHOT closed {bot_id} {raw}");
        assert_eq!(persisted[0]["status"], "failed", "the persisted task failed at the timeout");
        assert_ne!(persisted[0]["worktree"]["left"], "inUse", "the persisted worktree is no longer held for work");
    }

    /// A synchronous caller with no Tokio runtime can still register a close: it just has no independent timer.
    #[test]
    fn a_stop_in_a_sync_context_does_not_panic_without_a_tokio_runtime() {
        use crate::chat::calls::context::tests::bot;
        // Set the fixture up inside Tokio (its test handles need a reactor), then leave the runtime context so the
        // `overdue` call below runs as a plain synchronous caller with no Tokio handle at all.
        let (hub, rx) =
            tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime").block_on(async {
                use crate::chat::calls::context::tests::hub;
                let hub = hub();
                hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
                hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
                hub.set_runtime("thread-1", |rt| {
                    rt.status = crate::hub::BotStatus::Working;
                    rt.started_at = Some(now_ms());
                });
                let rx = hub.attach_bot_for_test("thread-1");
                let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
                let task = Task { settling: Some(late), ..working("i1", "thread-1") };
                hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
                (hub, rx)
            });
        assert!(tokio::runtime::Handle::try_current().is_err(), "no Tokio runtime in this thread");
        overdue(&hub, "b1", "thread-1");
        assert!(stop_held(&hub, "thread-1"), "the close is held without panicking in a sync context");
        drop(rx);
    }

    #[tokio::test]
    async fn a_thread_with_no_actor_is_closed_without_waiting_for_a_stop() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let late = Settling { at: now_ms() - phase::SETTLE_DEADLINE_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

        overdue(&hub, "b1", "thread-1");
        assert!(!stop_held(&hub, "thread-1"), "there is nothing to wait for");
        let ended = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::NoReport)));
    }

    /// After a host restart a thread asked for its report is asked again, its deadline from then.
    #[tokio::test]
    async fn a_thread_asked_for_its_report_is_asked_again_after_a_restart() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        let old = Settling { at: 1, why: SettleWhy::BackgroundEnded };
        let task = Task { settling: Some(old), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        let asked = || {
            let entries = hub.store.history("thread-1", i64::MAX, 10).expect("its transcript");
            entries.iter().filter(|e| e.data["from"] == "host").count()
        };
        ask_again(&hub, "b1", &thread);
        let settling = tasks::load(&hub.store, "b1")[0].settling.expect("still asked");
        assert_eq!((asked(), settling.why), (1, SettleWhy::BackgroundEnded));
        assert!(settling.at > 1, "its deadline counts from now");
    }

    #[test]
    fn a_routine_run_asked_for_its_report_fails_without_one_and_only_a_joined_progress_counts() {
        let routine: Source =
            serde_json::from_value(json!({"kind": "routine", "id": "r", "run": "u"})).expect("a routine run");
        let asked = Some(Settling::now(SettleWhy::BackgroundEnded));
        let mut tasks = [
            Task { source: routine.clone(), ..working("a", "t1") },
            Task { source: routine, settling: asked, ..working("b", "t2") },
            Task { progress: Some("Building.".into()), ..working("c", "t3") },
        ];
        let pass = end(&mut tasks, "t1", Outcome::Done(None)).expect("ended");
        assert_eq!((pass.status, pass.failure), (Status::Done, None), "nothing to tell");
        let silent = end(&mut tasks, "t2", Outcome::Done(None)).expect("ended");
        assert_eq!((silent.status, silent.failure), (Status::Failed, Some(Failure::NoReport)));
        let stopped = end(&mut tasks, "t3", Outcome::Stopped).expect("ended");
        assert!(finished_properties(&stopped, None).get("progressJoined").is_none());
    }

    #[test]
    fn a_box_with_a_task_that_failed_on_background_work_still_reads() {
        let saved = json!([{"id": "a", "title": "t", "brief": "b", "status": "failed", "order": 0, "createdAt": 1,
            "failure": "background", "held": true}]);
        let tasks: Vec<Task> = serde_json::from_value(saved).expect("an older box reads");
        assert_eq!(tasks[0].failure, Some(Failure::Background));
    }

    #[test]
    fn work_finished_names_the_agent_and_what_the_host_could_not_hand_over() {
        let mut tasks = [working("a", "t1"), working("b", "t2")];
        let error = anyhow!("no such chat");
        let lost = end(&mut tasks, "t1", Outcome::not_dispatched(&error)).expect("ended");
        assert_eq!(lost.result.as_deref(), Some("it could not start: no such chat"), "to its bot, it could not start");
        assert_eq!(lost.failure, Some(Failure::Start), "as its task says, for its routine or request");
        let saved = serde_json::to_string(&tasks).expect("a box");
        assert!(!saved.contains("dispatch"), "a host from before `dispatch` still reads the box: {saved}");
        let told = finished_properties(&lost, Some("claude"));
        assert_eq!(
            (&told["outcome"], &told["error"], &told["agent"]),
            (&json!("failed"), &json!("dispatch"), &json!("claude"))
        );
        assert_eq!(told["waitedMs"], json!(1), "from added to started");
        let never = end(&mut tasks, "t2", Outcome::not_started(&error)).expect("ended");
        let told = finished_properties(&never, None);
        assert_eq!((told["error"].as_str(), told.get("agent")), (Some("start"), None), "no thread, no agent");
        let unstarted = Task { started_at: None, ..never };
        assert_eq!(finished_properties(&unstarted, None).get("waitedMs"), None, "it never started");
    }

    #[test]
    fn setup_cut_off_by_the_time_limit_ends_as_timed_out_not_as_a_start_failure() {
        let ended = |error: anyhow::Error| match Outcome::start_failed(&error) {
            Outcome::Failed(failure, why) => (failure, why),
            _ => panic!("a turn that couldn't start fails"),
        };
        let timed_out = (Failure::TimedOut, crate::routines::TIMED_OUT.to_owned());
        assert_eq!(ended(anyhow::Error::new(SetupTimedOut)), timed_out);
        assert_eq!(
            ended(anyhow::Error::new(SetupTimedOut).context("starting the turn")),
            timed_out,
            "under context too"
        );
        let other = ended(anyhow!("agent process exited"));
        assert_eq!(other, (Failure::Start, "it could not start: agent process exited".to_owned()));
    }

    #[test]
    fn work_finished_says_whether_its_worktree_was_kept_or_gone() {
        let with = |left: &str| -> Task {
            let worktree = json!({"branch": "codync/t", "path": "/w", "cwd": "/w", "base": "abc", "left": left});
            let mut task = json!(working("a", "t1"));
            task["worktree"] = worktree;
            serde_json::from_value(task).expect("a task")
        };
        let kept = finished_properties(&with("kept"), None);
        assert_eq!((kept.get("kept"), kept.get("worktreeGone")), (Some(&json!(true)), None));
        let gone = finished_properties(&with("gone"), None);
        assert_eq!((gone.get("kept"), gone.get("worktreeGone")), (None, Some(&json!(true))));
        let removed = finished_properties(&with("removed"), None);
        assert_eq!((removed.get("kept"), removed.get("worktreeGone")), (None, None));
    }

    #[test]
    fn only_the_bots_own_report_is_cut() {
        let long = "x".repeat(MAX_REPORT + 10);
        let mut tasks = [working("a", "t1"), working("b", "t2")];
        tasks[1].source = Source::Routine { id: "r".into(), run: "1".into() };
        let report = end(&mut tasks, "t1", Outcome::Done(Some(long.clone()))).expect("ended");
        assert!(report.result.expect("a result").len() < long.len());
        let routine = end(&mut tasks, "t2", Outcome::Done(Some(long.clone()))).expect("ended");
        assert_eq!(routine.result, Some(long), "a routine's message is posted whole");
    }

    #[test]
    fn a_task_a_restart_cut_off_waits_again_once_then_fails() {
        let mut tasks = [working("a", "t1")];
        assert!(end(&mut tasks, "t1", Outcome::Failed(Failure::Restart, CUT_OFF.into())).is_none());
        let task = &tasks[0];
        assert!(task.status == Status::Waiting && task.cut_in && task.thread.is_none(), "{task:?}");

        tasks[0].status = Status::Working;
        tasks[0].thread = Some("t2".into());
        let failed = end(&mut tasks, "t2", Outcome::Failed(Failure::Restart, CUT_OFF.into())).expect("ended");
        assert_eq!((failed.status, failed.failure), (Status::Failed, Some(Failure::Restart)));
        assert_eq!(failed.result.as_deref(), Some(CUT_OFF));
    }

    #[test]
    fn a_routine_run_or_a_request_is_never_done_twice_and_a_silent_run_is_no_failure() {
        let routine = Source::Routine { id: "r".into(), run: "run".into() };
        let mut tasks = [
            Task { source: routine.clone(), ..working("a", "t1") },
            Task { source: Source::Request { id: None }, ..working("b", "t2") },
            Task { source: routine, ..working("c", "t3") },
        ];
        for thread in ["t1", "t2"] {
            let cut = end(&mut tasks, thread, Outcome::Failed(Failure::Lost, "lost".into())).expect("it ends at once");
            assert_eq!((cut.status, cut.failure), (Status::Failed, Some(Failure::Lost)), "{thread}");
        }
        let silent = end(&mut tasks, "t3", Outcome::Done(None)).expect("ended");
        assert_eq!((silent.status, silent.failure, silent.result), (Status::Done, None, None));
        assert_eq!(silent.report.expect("the run's end still goes to its routine").outcome, Ok(String::new()));
        assert_eq!(json!(Failure::TimedOut), "timed_out");
    }

    /// A stop's held close that a message reopened before its receipt must not settle the new turn's worktree.
    #[tokio::test]
    async fn a_task_reopened_during_finished_keeps_its_worktree() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let path = crate::service::data_dir().join("worktrees").join(&bot_id).join(&task_id);
        let cwd = path.to_string_lossy().into_owned();
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", &cwd)).expect("saved");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", &cwd) };
        hub.store.save_bot(&thread).expect("saved");
        hub.set_runtime(&bot_id, |rt| rt.status = crate::hub::BotStatus::Working);
        hub.set_runtime(&thread_id, |rt| {
            rt.status = crate::hub::BotStatus::Working;
            rt.started_at = Some(now_ms());
        });
        let mut rx = hub.attach_bot_for_test(&thread_id);
        let _timer = inject_stop_timer(&hub);
        std::fs::create_dir_all(&path).expect("a worktree to protect");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let mut row =
            serde_json::to_value(Task { settling: Some(late), ..working(&task_id, &thread_id) }).expect("row");
        row["worktree"] = json!({
            "branch": format!("codync/{task_id}"), "path": path, "cwd": path, "base": "abc", "left": "inUse"
        });
        hub.store.kv_set(&format!("{}{}", tasks::PREFIX, bot_id), &json!([row]).to_string()).expect("saved");

        // `overdue` ends the task, sends Cmd::Stop and holds the close for the stopped turn.
        overdue(&hub, &bot_id, &thread_id);
        assert!(matches!(rx.try_recv(), Ok(Cmd::Stop)), "the actor was asked to stop");
        assert!(stop_held(&hub, &thread_id), "the close waits for the stopped turn to report");
        assert!(tasks::load(&hub.store, &bot_id).iter().all(|task| task.status == Status::Failed), "the task ended");

        // A user message lands after the task ended but before the stop receipt: it reopens the task for a new turn.
        let answer =
            message(&hub, &bot_id, &task_id, "one more thing", &[], &format!("reopen-{tag}")).expect("reopened");
        assert_eq!(answer["reopened"], true, "the message reopened the ended task");
        let live = tasks::load(&hub.store, &bot_id);
        assert!(live.iter().any(|task| task.id == task_id && task.status == Status::Working), "reopened");

        // The actor's stop receipt now arrives: its held close belongs to the task that ended, not the reopened one.
        stop_reported(&hub, &thread_id);
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(!stop_held(&hub, &thread_id), "the stale close was released");
        let still = tasks::load(&hub.store, &bot_id);
        assert!(
            still.iter().any(|task| task.id == task_id && task.status == Status::Working),
            "the reopened task stays at work"
        );
        assert!(path.exists(), "the reopened task's worktree is not deleted by the old turn's close");
    }

    /// A task waiting on a resend is busy until the absolute hard cap; at that cap it fails with `NoReport` and the
    /// waiting resend is cancelled too, so the report line no longer says it will send again.
    #[tokio::test]
    async fn a_hard_cap_end_clears_a_waiting_resend() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b-h", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b-h".into()), ..bot("thread-h", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        crate::agent::fallback::resend::schedule(
            &hub,
            "thread-h",
            now_ms() + 60_000,
            vec!["e1".into()],
            Some("n1".into()),
        )
        .expect("scheduled a resend");
        assert!(phase::busy(&hub, "thread-h"), "the waiting resend keeps the settling task busy");
        let late = Settling { at: now_ms() - phase::SETTLE_HARD_CAP_MS, why: SettleWhy::NoText };
        let task = Task { settling: Some(late), ..working("i-h", "thread-h") };
        hub.store.kv_set(&format!("{}b-h", tasks::PREFIX), &json!([task]).to_string()).expect("saved");

        overdue(&hub, "b-h", "thread-h");
        let ended = tasks::load(&hub.store, "b-h").remove(0);
        assert_eq!((ended.status, ended.failure), (Status::Failed, Some(Failure::NoReport)));
        assert!(!crate::agent::fallback::resend::waits(&hub.store, "thread-h"), "the resend is let go");
        assert_eq!(crate::agent::fallback::resend::pending(&hub.store, "thread-h"), None);
    }
}
