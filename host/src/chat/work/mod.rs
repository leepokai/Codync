//! Work a bot does away from its chat, so the chat keeps answering
//! ([work](../../../../docs/features/work.md)).
//!
//! What the bot should work on is a **task** in its box ([`tasks`]). A **thread** works tasks, one at a time: a
//! **thread bot**, a `bots` row of its own (`BotConfig::thread_of`) copied from its bot, with its own actor, agent
//! process, session and transcript, because everything a running turn touches is keyed by bot id. Its memory is its
//! bot's (`BotConfig::as_owner`). It starts in a new session of its own with its task's message, never told the chat;
//! its instructions depend on where the task came from (`chat::context::render`). [`dispatch`] gives waiting tasks to
//! threads, up to the bot's `maxThreads`; a thread's last message of a turn is its task's result and goes back to the
//! bot's side of the conversation it was handed out in, or of the one with that thread (`chat::rounds`), whose
//! conclusion reaches the chat (`team::conclusion`). A routine run is a task too ([`sources`]): its result goes to the
//! chat as the routine's message. No client lists a thread bot: they see `work` on the bot and fetch a thread's
//! transcript by id.
//!
//! Here: a thread's life from its turn's end to its report. [`steer`] has what the user and the bot do to a task,
//! [`tools`] the bot's tools ([`update`] new words for a task, [`tell`] what the host posts to its thread, [`recall`] looking back,
//! [`asks`] whom a thread may ask), [`prompts`] the words, [`worktree`] the git worktree of a thread that
//! works beside another in one repository ([`fill`] what a new one is given), [`plain`] threads without a bot,
//! [`watch`] the watchdog that wakes the bot for a thread that looks stuck, [`archive`] the threads that ended over a
//! week ago.

pub mod archive;
pub mod asks;
pub mod context_use;
mod details;
mod dispatch;
pub mod external;
mod fill;
mod later;
mod leftovers;
pub mod level;
pub mod names;
mod nested;
mod outcome;
mod overlap;
mod phase;
pub mod plain;
pub mod plan;
pub mod plan_ring;
mod prompts;
pub mod pull;
mod recall;
mod rename;
mod seen;
mod sources;
mod steer;
mod sweep;
mod task_card;
mod tasks;
mod tell;
mod thread;
mod thread_chain;
mod thread_model;
mod thread_options;
mod tools;
mod update;
mod watch;
mod worktree;

pub use details::words;
pub use dispatch::{Wait, as_side, dispatch};
pub use prompts::looked_words;
pub use prompts::{BRIEF, EACH_TURN, in_thread, relayed, report_prompt, report_words};
pub use prompts::{Writer, WrittenBy};
pub use rename::{by_thread as rename_by_thread, checked as checked_title, rename, title_by_app};
pub use seen::{card_alert_target, mark_seen, user_started};
pub use sources::{access_of, add_routine, add_thread, ceiling_of, routines_changed, source_of};
pub use steer::{Steer, cut_in, drop_task, first, retry, start_anyway, stop, stop_by};
#[cfg(test)]
pub use tasks::put_working_for_test;
pub use tasks::{
    Approval, AskedFrom, FromGroup, Kind, Model, Origin, Setup, Source, Status, doing, going_on, outside, reporting,
    waiting_threads, wire, working_threads,
};
pub use tasks::{Party, rewrite_approvals, task_title, thread_ended_by, thread_of_task, thread_works, threads_working};
pub use tell::{Concluded, NOT_WORKING, conclude, is_passed_on, kept, tell_choice};
pub use thread::{
    Refused as ThreadRefused, heard, message, picked_up, read_apps_words, reopen_for_answer, rest, resume, taken_out,
    thread as thread_of, unhear, users_words, wake, went_on, written,
};
pub use thread_model::{Agent as ThreadAgent, Pick as ThreadPick, set_model as set_thread_model, switch_back};
pub use thread_options::{Options as ThreadOptions, set_options as set_thread_options};
#[cfg(test)]
pub use tools::thread_may;
pub use tools::{SEND, TOOLS, acting_as, call, chat_owner, own_thread, refuse_chat_only, tools};
pub use update::by_app;
pub use watch::{look_prompt, tried};
pub(crate) use worktree::for_step as workflow_checkout;
pub use worktree::{
    Left, Worktree, create as create_worktree, enter as enter_worktree, in_repo, is_worktree,
    settle as settle_worktree, usable as usable_worktree,
};

use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::analytics::errors::host_error;
use crate::analytics::{self, Event};
use crate::chat::group::{self, chats};
use crate::chat::rounds::{self, End};
use crate::chat::team::{conclusion, conversation};
use crate::hub::Hub;
use crate::store::rounds::{Reason, Via};
use crate::store::{BotConfig, Entry, Store, now_ms};
use anyhow::{Result, anyhow};
pub use phase::SettleWhy;
use phase::Settling;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tasks::Task;

/// An ended task stays in its box this long, then goes to the [`archive`] with its thread, kept until the user's
/// `threadKeepDays`; `recall_task` still reads it for [`tasks::PAST_MS`].
const KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_TITLE: usize = 80;
pub const MAX_BRIEF: usize = 32_000;
/// How much of a thread's last message its task's report carries.
const MAX_REPORT: usize = 8_000;
/// A report shorter than this many characters may only point back to what the round said before ([`with_progress`]).
const POINTER_MAX: usize = 200;
/// Why a task that a host restart cut off, and that can't pick up, didn't finish.
pub const CUT_OFF: &str = "the computer's Codync restarted while it worked";
/// Why a task failed that Codync itself broke in (`agent::bot::revive`).
pub const BROKE: &str = "something went wrong in Codync while it worked";
/// Why a task whose thread's turn never began didn't finish; the error follows.
const NOT_STARTED: &str = "it could not start: ";

/// What a task came to, for its bot. Equal to another when it is the same one (its task, `at` and where it goes),
/// whatever that says: a task that goes on has the next.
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
    /// The carried level of the turn that wrote this report (`docs/architecture/permissions.md#message-levels`): none
    /// for this computer's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<crate::access::Level>,
    /// True when a finished task was reopened, failed to start, and therefore stayed done with its earlier result:
    /// `outcome` is `Err(why)` telling whoever sent the words, without turning the task or its capsule red.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stayed_done: bool,
    /// When it was made (ms).
    #[serde(default)]
    pub at: i64,
    /// Where the round it is of was asked for, which it goes to (one for each place, `Task::asked_from`). A question
    /// there waits until it was read, whatever its thread goes on with.
    #[serde(default)]
    pub from: AskedFrom,
}

impl PartialEq for Report {
    fn eq(&self, other: &Self) -> bool {
        (&self.task, self.at, &self.from) == (&other.task, other.at, &other.from)
    }
}

impl Eq for Report {}

impl Report {
    /// The last turn of `thread` wrote it: the ceiling that carried holds the turn that reads it, which goes on as far
    /// into its chain as the thread's work came. Never at its start, as the user's own turn does.
    fn left_by(&mut self, hub: &Hub, thread: &str) {
        let carried = hub.ceilings.carried(thread);
        if carried.is_ceiling() {
            self.level = Some(crate::access::Level::of(carried));
        }
        self.hops = hub.work.reached(thread).map_or(self.hops, |hops| hops.max(1));
    }

    /// The ceiling the bot's chat turn for this report runs under (`Allow` when none).
    pub fn access(&self) -> codync_network::Access {
        self.level.map_or(codync_network::Access::Allow, crate::access::Level::ceiling)
    }

    /// The question it is for.
    pub fn question(&self) -> Option<&str> {
        self.from.question.as_deref()
    }

    /// Its task didn't finish. One that stayed done did, whatever kept it from starting again.
    pub const fn failed(&self) -> bool {
        self.outcome.is_err() && !self.stayed_done
    }
}

/// How a thread's turn ended (from its actor).
#[derive(Clone)]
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
#[derive(Default)]
pub struct Work {
    /// Thread → how far into its chain its work is: every turn of it goes on from there, until the user writes to it.
    chain: Mutex<HashMap<String, u8>>,
    /// Bot → the tasks its running turn added: a turn the user stops takes them with it.
    added: Mutex<HashMap<String, Vec<String>>>,
    /// Held across each change to a box (`tasks::change`).
    boxes: Mutex<()>,
    /// Bot → its box's next hourly look (`sweep`), while the box holds work.
    sweeps: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    /// What the watchdog remembers of the threads it looks at (`watch`).
    watch: Mutex<watch::Memory>,
    /// The conflicts threads were told of (`overlap`).
    overlaps: Mutex<overlap::Told>,
    /// Whether a look for conflicting threads is running (`overlap::start`).
    overlap_busy: AtomicBool,
    /// (task, stage) whose failure to look for a conflict was reported (`overlap`).
    overlap_failures: Mutex<HashSet<(String, overlap::Stage)>>,
    /// Threads whose turn the host stops because it hung instead of reporting (`watch`), until it ended.
    hung: Mutex<HashSet<String>>,
    /// Thread → its pull request's last look (`pull`).
    pulls: pull::Looks,
    /// Bot → the header rings its `work` last carried (`plan_ring`).
    rings: plan_ring::Rings,
}

impl Work {
    /// `thread` works on what is `hops` into its chain, however far it was before.
    fn answering(&self, thread: &str, hops: u8) {
        self.chain.locked().insert(thread.to_owned(), hops);
    }

    /// `thread` is `hops` into its chain, or further when it already was.
    pub(crate) fn carry(&self, thread: &str, hops: u8) {
        self.chain.locked().entry(thread.to_owned()).and_modify(|at| *at = (*at).max(hops)).or_insert(hops);
    }

    pub(crate) fn hops(&self, thread: &str) -> u8 {
        self.reached(thread).unwrap_or(0)
    }

    /// [`Self::hops`], once a turn of its began.
    fn reached(&self, thread: &str) -> Option<u8> {
        self.chain.locked().get(thread).copied()
    }
}

/// Whether the host message `data` waits for the running turn to end rather than stop it.
pub fn never_interrupts(data: &Value) -> bool {
    data[tell::CONCLUDED] == true || data[overlap::FIELD] == true
}

/// The hop that work `bot`'s running turn adds, or has go on, takes in its chain (work that goes on in a row with no
/// message of the user's in between: a report's turn adding the next task, or having an ended thread go on). Near
/// the usage limit of `bot`'s agent or the one its threads start on, the chain pauses (`limit`): the user gets the
/// Continue notice in `chat` and the bot [`limit::PAUSED`]. Past `bot`'s brake on rounds (`limit::rounds`), refused.
fn next_hop(hub: &Hub, bot: &BotConfig, chat: &str, turn: &str) -> Result<u8, Brake> {
    use crate::chat::team::limit;
    let hops = limit::brake(hub, chat, turn, limit::Via::Work, [bot, &crate::agent::fallback::threads(bot)])
        .map_err(Brake::Usage)?
        .saturating_add(1);
    limit::rounds(hub, bot, hops).map_err(Brake::Rounds)?;
    Ok(hops)
}

/// Why work couldn't take one more hop ([`next_hop`]).
#[derive(Debug)]
enum Brake {
    /// The chain paused near the usage limit.
    Usage(&'static str),
    /// It went as far as the bot's brake on rounds.
    Rounds(String),
}

/// The report of `bot`'s task `id` that hasn't reached it yet.
#[cfg(test)]
pub fn report_of(store: &Store, bot: &str, id: &str) -> Option<Report> {
    tasks::load(store, bot).iter().find(|task| task.id == id).and_then(report)
}

/// `task`'s report that hasn't reached its bot yet, with where the work is, as its worktree stands now.
#[cfg(test)]
fn report(task: &Task) -> Option<Report> {
    task.report.as_ref().map(|report| as_now(task, report))
}

/// `report` of `task` as that is now: where the work is, and what it is called.
fn as_now(task: &Task, report: &Report) -> Report {
    Report { worktree: task.worktree.clone(), title: task.title.clone(), ..report.clone() }
}

/// Those of `reports` on `bot`'s work that are still to be read, with where the work is, as its worktree stands now. A
/// task has each until then, unless the user had it start over (`steer::retry`) or removed it since.
pub fn unread(store: &Store, bot: &str, reports: &[Report]) -> Vec<Report> {
    let tasks = tasks::load(store, bot);
    let now = |report: &Report| {
        let task = tasks.iter().find(|task| task.unread().any(|unread| unread == report))?;
        Some(as_now(task, report))
    };
    reports.iter().filter_map(now).collect()
}

/// Whether work `bot` handed out for `question` still owes a report: one a thread is at work on, or one on its way,
/// beside those in `read`, which the turn that asks has in hand. Once the user took a thread over, what it does for them
/// owes none.
pub fn works_for(store: &Store, bot: &str, question: &str, read: &[Report]) -> bool {
    let owes = |task: &Task| task.is_for(question) && !task.status.ended() && task.reply_to == tasks::ReplyTo::Source;
    let unread =
        |task: &Task| task.unread().any(|report| report.question() == Some(question) && !read.contains(report));
    tasks::load(store, bot).iter().any(|task| unread(task) || owes(task))
}

/// `bot`'s thread bots, without its group chats (`chat::group::chats`), which aren't the box's.
pub fn of(store: &Store, bot: &str) -> Vec<BotConfig> {
    let rows = store.thread_bots_of(bot).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't list threads");
        Vec::new()
    });
    let mut threads: Vec<BotConfig> = rows.into_iter().map(|r| r.config).filter(BotConfig::in_box).collect();
    threads.sort_by_key(|c| c.created_at);
    threads
}

/// What `thread`, one of bot `cfg`'s, takes from it as it is now: the chain behind its head (what it was started on or
/// switched to, else the bot's own; `fallback::chain`), with Thread settings on the threads' own; computer use and
/// Manage the team, only while the bot has them, its memory switches, Compact while idle and Keep the cache warm; and,
/// unless the thread keeps its own (`tasks::own_of`), its threads' mode, Fast mode (on the agent they run on only) and
/// when its chats are summarized (`fallback::threads`: Thread settings' where set, else the bot's; `tasks`: the bot's
/// box).
fn follow(store: &Store, cfg: &BotConfig, tasks: &[Task], thread: &mut BotConfig) {
    thread.computer = cfg.computer;
    thread.browser = cfg.browser;
    thread.manage_team = cfg.manage_team;
    thread.agent_messaging = cfg.agent_messaging;
    thread.harness_mcp = cfg.harness_mcp;
    thread.harness_memory = cfg.harness_memory;
    thread.codync_memory = cfg.codync_memory;
    thread.remember_person = cfg.remember_person;
    thread.idle_compaction = cfg.idle_compaction;
    thread.idle_compaction_after = cfg.idle_compaction_after;
    thread.idle_compaction_size = cfg.idle_compaction_size;
    thread.cache_warming = cfg.cache_warming;
    let chain = crate::agent::fallback::threads(cfg);
    let own = tasks::own_of(tasks, &thread.id);
    crate::agent::fallback::chain::follow(thread, &chain);
    plan::hold_fallbacks(store, thread);
    thread.compaction = own.compaction.unwrap_or(chain.compaction);
    thread.fast_mode = own.fast_mode.unwrap_or(chain.fast_mode && thread.backend == chain.backend);
    thread.mode = tasks::approval_of(cfg, tasks, thread).mode;
}

/// Thread `was`, which no actor runs, as `follow` gave it chain `now`: the fallback its main session is on (`from`)
/// with the thread it leaves for, when `now` no longer has that step.
fn lost(store: &Store, was: &BotConfig, now: &BotConfig) -> Option<(BotConfig, BotConfig)> {
    let step = crate::agent::bot::lost_step(store, was, now)?;
    Some((crate::agent::fallback::effective(was, step), now.clone()))
}

/// Each thread `lost` found goes back to its head as a switch while no actor runs does (`thread_model::switch`):
/// the agent it left doesn't reopen another's session, and its next message carries the conversation. Outside the
/// emit lock, which writing the handoff's line takes.
fn hand_off_lost(hub: &Hub, lost: Vec<(BotConfig, BotConfig)>) {
    for (from, to) in lost {
        let session = hub.store.bot(&to.id).ok().flatten().and_then(|row| row.session_id);
        let left = crate::agent::bot::leave_fallback(hub, &to)
            .and_then(|()| crate::agent::bot::owe_switch(hub, &from, &to, session));
        if let Err(error) = left {
            tracing::warn!(thread = %to.id, error = format!("{error:#}"), "couldn't move a thread off a fallback it lost");
        }
    }
}

/// `cfg`'s own agent, login, command or model, fallbacks, computer use, Manage the team, the agent's own session
/// messaging, compaction, memory switches or mode changed: its threads fall back the same way from their next agent
/// on, as the bot does, and take the rest from it (`follow`; a running turn switches mode right
/// away where the agent can, see `Cmd::Reconfigure`). Under the box's lock, which a new or reopened thread is saved under
/// as the bot then reads, so none misses this change; read, saved and sent under one lock, so nothing a thread saves
/// meanwhile is lost and a later change reaches it after this one.
pub fn bot_changed(hub: &Hub, cfg: &BotConfig) {
    let _boxes = hub.work.boxes.locked();
    let g = hub.emit_lock.locked();
    // The bot as saved now, not as this caller saved it: two changes at once reach the threads in the order they
    // were saved, the later one last.
    let saved = hub.store.bot(&cfg.id).ok().flatten().filter(|row| !row.deleted).map(|row| row.config);
    let cfg = saved.as_ref().unwrap_or(cfg);
    let mut threads = of(&hub.store, &cfg.id);
    let tasks = tasks::load(&hub.store, &cfg.id);
    let mut lost_steps = Vec::new();
    for thread in &mut threads {
        let was = thread.clone();
        follow(&hub.store, cfg, &tasks, thread);
        // A running thread moves off it itself (`Cmd::Reconfigure`).
        if !hub.has_actor(&thread.id) {
            lost_steps.extend(lost(&hub.store, &was, thread));
        }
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
    drop(g);
    hand_off_lost(hub, lost_steps);
}

/// Thread `thread` of `bot`'s, saved as it follows its bot now (`follow`; `tasks`: the box, held under its lock): a
/// thread back from the archive missed every change while it was parked.
fn follow_now(hub: &Hub, bot: &str, tasks: &[Task], thread: &str) {
    let g = hub.emit_lock.locked();
    let (Ok(Some(cfg)), Ok(Some(mut row))) = (hub.store.bot(bot), hub.store.bot(thread)) else { return };
    let was = row.config.clone();
    follow(&hub.store, &cfg.config, tasks, &mut row.config);
    if let Err(error) = hub.store.save_bot(&row.config) {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't give a thread its bot's settings");
        analytics::approvals_sync_failed(hub, analytics::ApprovalsStage::Save);
        return;
    }
    drop(g);
    hand_off_lost(hub, lost(&hub.store, &was, &row.config).into_iter().collect());
}

/// At host start, before threads resume (`pick_up` starts their actors from their rows): each thread takes from its bot what `bot_changed` keeps
/// so from then on (a row saved before that, or one a failed save left behind), and each group chat its member's setup
/// as `group::chats::sync` gives it (a change of the member's while the chat didn't run reaches it only at its next
/// room turn). A thread found stale is reported (`approvals_sync_failed` `stale`); a group chat isn't, as that wait is
/// by design.
fn align_threads(hub: &Hub) {
    let g = hub.emit_lock.locked();
    let mut lost_steps = Vec::new();
    // Each bot and its box, read once for all its threads.
    let mut bots: HashMap<String, Option<(BotConfig, Vec<Task>)>> = HashMap::new();
    let aligned: Vec<BotConfig> = hub
        .store
        .thread_bots()
        .unwrap_or_default()
        .into_iter()
        // A thread's side session takes its thread's setup at its next turn (`group::chats::sync`).
        .filter(|row| !row.config.is_thread_side())
        .filter_map(|row| {
            let was = row.config;
            let bot = bots.entry(was.owner().to_owned()).or_insert_with_key(|owner| {
                let cfg = hub.store.bot(owner).ok().flatten().filter(|row| !row.deleted)?.config;
                let tasks = tasks::load(&hub.store, owner);
                Some((cfg, tasks))
            });
            let (cfg, tasks) = bot.as_ref()?;
            if was.is_group_chat() {
                let synced = as_side(cfg, cfg.clone(), was.id.clone(), was.created_at);
                return (serde_json::to_value(&synced).ok() != serde_json::to_value(&was).ok()).then_some(synced);
            }
            let mut aligned = was.clone();
            follow(&hub.store, cfg, tasks, &mut aligned);
            lost_steps.extend(lost(&hub.store, &was, &aligned));
            let stale = was.mode != aligned.mode;
            if stale {
                let asks_nothing = |c: &BotConfig| codync_agent::modes::asks_nothing(c.mode.as_deref());
                let freer = asks_nothing(&was) && !asks_nothing(&aligned);
                analytics::approvals_sync_failed(hub, analytics::ApprovalsStage::Stale { freer });
            }
            let moved = was.fallbacks != aligned.fallbacks;
            // A plan's chain also changes with what this computer's sandbox holds (`plan::hold_fallbacks`).
            if moved && !was.plan {
                analytics::thread_fallbacks_stale(hub, &was.backend);
            }
            let rest =
                |c: &BotConfig| (c.computer, c.browser, c.manage_team, c.compaction, c.idle_choice(), c.cache_warming);
            (stale || moved || rest(&was) != rest(&aligned)).then_some(aligned)
        })
        .collect();
    if let Err(error) = hub.store.save_bots(&aligned) {
        tracing::warn!(error = format!("{error:#}"), "couldn't give threads their bots' settings");
        analytics::approvals_sync_failed(hub, analytics::ApprovalsStage::Save);
        return;
    }
    drop(g);
    hand_off_lost(hub, lost_steps);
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
/// chat there (`chat::group::chats`), as a side's on its page, else the chat's own.
pub fn card_actor(card: &Entry) -> String {
    if let Some(actor) = card.data["workflowActor"].as_str()
        && card.kind == "permission"
        && card.data["workflowStepId"].is_string()
    {
        return actor.to_owned();
    }
    if let Some((page, side)) = rounds::card_place(&card.data) {
        return chats::id(page, side);
    }
    if let Some(thread) = card.data["thread"]["id"].as_str() {
        return thread.to_owned();
    }
    match card.data["author"].as_str() {
        Some(member) if member != card.bot_id => chats::id(&card.bot_id, member),
        _ => card.bot_id.clone(),
    }
}

/// A direct follow-up stays local through retries, a host restart and replies
/// to a request it sent. External apps retain their original permissions.
pub fn direct_input(data: &Value) -> bool {
    users_words(data) && data["decisionId"].is_null()
}

pub fn direct(hub: &Hub, cfg: &BotConfig) -> bool {
    task_of(&hub.store, cfg).is_none_or(|task| {
        task.reply_to == tasks::ReplyTo::Thread || task.source.is_user() && task.started_by.is_none()
    }) || hub
        .runtime(&cfg.id)
        .message
        .and_then(|id| hub.store.entry(&id))
        .is_some_and(|entry| direct_input(&entry.data))
}

/// The id of the task that `thread` works on.
pub(crate) fn task_id_of(store: &Store, thread: &str) -> Option<String> {
    let cfg = store.bot(thread).ok().flatten()?.config;
    task_of(store, &cfg).map(|task| task.id)
}

fn task_of(store: &Store, cfg: &BotConfig) -> Option<Task> {
    tasks::of_thread(&tasks::load(store, cfg.thread_of.as_deref()?), &cfg.id).cloned()
}

/// Local user or bot work, excluding group, plan, routine, external app and remote tasks.
pub(crate) fn local_workflow_task(store: &Store, cfg: &BotConfig) -> Option<String> {
    let task = task_of(store, cfg)?;
    (cfg.in_box()
        && !cfg.plan
        && cfg.workflow.is_none()
        && task.kind.is_work()
        && task.source.own()
        && task.chat.is_own()
        && task.started_by.is_none()
        && task.setup.remote.is_none())
    .then_some(task.id)
}

/// The task thread `cfg` works on, or worked on last (in its bot's box, else the archive), which its conversation
/// stands for.
fn shown_task(store: &Store, cfg: &BotConfig) -> Option<Task> {
    let owner = cfg.thread_of.as_deref()?;
    let task = tasks::display_task(&tasks::load(store, owner), &cfg.id).cloned();
    task.or_else(|| archive::last_of(store, owner, &cfg.id))
}

pub fn conversation_task(store: &Store, cfg: &BotConfig) -> Option<(String, String)> {
    shown_task(store, cfg).map(|task| (task.id, task.title))
}

/// What a thread is called: its task's title (its row carries its bot's name); any other bot's own name.
pub fn side_name(store: &Store, cfg: &BotConfig) -> String {
    let thread = cfg.is_thread() && !cfg.is_group_chat();
    if thread {
        // interface-text-ok: stands in for a name, which no app translates
        conversation_task(store, cfg).map_or_else(|| "Thread".into(), |(_, title)| title)
    } else {
        cfg.name.clone()
    }
}

/// The task of thread `cfg` when it works in a folder on another computer: its id, its title and that folder.
pub fn task_remote(
    store: &Store,
    cfg: &BotConfig,
) -> Option<(String, String, Option<String>, crate::remote_work::folder::RemoteFolder)> {
    let task = task_of(store, cfg)?;
    Some((task.id, task.title, task.setup.worktree_name, task.setup.remote?))
}

/// Keeps what became of thread `cfg`'s folder on another computer (the worktree made there).
pub fn set_task_remote(hub: &Hub, cfg: &BotConfig, remote: crate::remote_work::folder::RemoteFolder) {
    update(hub, cfg, "its remote folder", |task| task.setup.remote = Some(remote));
}

/// The project folder the task of thread `cfg` was set to work in, when it names one.
pub fn task_folder(store: &Store, cfg: &BotConfig) -> Option<String> {
    task_of(store, cfg)?.setup.cwd
}

/// The project thread `cfg` made its Codync worktree of (`worktree::is_worktree`): the folder the host made it of, as
/// it saved it then (never the bot's default project now, nor read from the worktree). None for any other folder.
pub fn worktree_project(store: &Store, cfg: &BotConfig) -> Option<String> {
    if !cfg.is_thread() || !is_worktree(&cfg.cwd) {
        return None;
    }
    if let Some(step) = cfg.id.strip_prefix("thread-workflow-") {
        return crate::workflows::isolation::source(store, step, &cfg.cwd);
    }
    task_of(store, cfg)?.worktree?.source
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

/// A turn of thread `cfg` starts on `messages`: one the user or an app wrote starts a new chain. Any other goes on in
/// the one it is in (`update::update`); a task's first, in the one it was added in
/// (`dispatch::begin`, or here after a host restart). One that is further into its chain takes the thread's work along.
pub fn thread_turn_starts(hub: &Hub, cfg: &BotConfig, messages: &[String]) {
    // A side of a page, or a member of a group, has no work of its own.
    if !cfg.is_thread() || cfg.is_group_chat() {
        return;
    }
    // It goes on after all, so a Stop of its turn before is over: who stops this one says so again.
    let task = task_of(&hub.store, cfg);
    if task.as_ref().is_some_and(|task| !task.status.ended() && task.stopped_by.is_some()) {
        update(hub, cfg, "its turn", |task| task.stopped_by = None);
    }
    if messages.iter().filter_map(|id| hub.store.entry(id)).any(|e| e.data["from"] != "host") {
        return hub.work.answering(&cfg.id, 0);
    }
    if let Some(task) = task {
        hub.work.chain.locked().entry(cfg.id.clone()).or_insert(task.hops);
    }
    if let Some(hops) = hub.team.chain_hops(&cfg.id).filter(|hops| *hops > 0) {
        hub.work.carry(&cfg.id, hops);
    }
}

/// A turn of thread `cfg` that the last host left goes on `hops` into its chain. Its task may have come further before
/// the user wrote to it, which started the count over.
pub fn thread_turn_resumes(hub: &Hub, cfg: &BotConfig, hops: u8) {
    if cfg.in_box() {
        hub.work.answering(&cfg.id, hops);
    }
}

/// Thread `cfg`'s turn ended, and its task waits for an answer: others may have its place meanwhile.
pub fn rests(hub: &Arc<Hub>, cfg: &BotConfig) {
    dispatch::run(hub, cfg.owner(), Some(&cfg.id));
}

/// `bot`'s own turn ended: the tasks it added may start now, since stopping that turn drops them. A turn the user
/// stopped takes the tasks it added with it.
pub fn turn_over(hub: &Arc<Hub>, bot: &str, stopped: bool) {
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
}

/// Thread `cfg`'s turn ended: its task says how, its result goes where its source reads it (the bot's own work: a
/// report, as a turn in the chat), and the dispatcher decides what the thread does next. A task the user stopped
/// reports nothing: they know. While a message the user wrote to its thread still waits for its turn the task isn't
/// over: that turn's end is its end. Nor while work the turn left runs in the background ([`Outcome::Waiting`]): the
/// task waits on it ([`phase::Phase::Background`]), its agent and session stay as they
/// are, and what the turn said is kept as progress. Nor when the turn said nothing to report: the host asks for the
/// report once ([`phase::Phase::Settling`]). Whether its agent and session stay for either.
pub fn finished(hub: &Arc<Hub>, cfg: &BotConfig, outcome: Outcome) -> bool {
    finish(hub, cfg, outcome, SAVE_AGAIN)
}

/// How long until an end that couldn't be saved is tried again, each time: a database another program holds is free
/// after a moment, a full disk only once somebody clears it. The hourly look (`sweep`) takes up what never was.
const SAVE_AGAIN: &[Duration] =
    &[Duration::from_secs(1), Duration::from_secs(10), Duration::from_mins(1), Duration::from_mins(10)];

/// [`finished`]; `again`: when to try again if the end can't be saved.
fn finish(hub: &Arc<Hub>, cfg: &BotConfig, outcome: Outcome, again: &'static [Duration]) -> bool {
    let hung = hub.work.hung.locked().remove(&cfg.id);
    // The host stopped it, not the user: its task owes a report and has none. One that came after all stands.
    let outcome = if hung && !matches!(outcome, Outcome::Done(Some(_))) { Outcome::Done(None) } else { outcome };
    // A group chat has no task: its turn's end is its page's, which waits for what the
    // turn left running (`rounds::ended`).
    let Some(bot) = cfg.thread_of.as_deref().filter(|_| cfg.in_box()) else {
        if conversation::of_fork(&hub.store, &cfg.id).is_none() {
            return false;
        }
        if matches!(outcome, Outcome::Waiting { .. }) {
            return true;
        }
        side_rests(hub, cfg);
        return false;
    };
    let (owner, thread) = (bot.to_owned(), cfg.id.clone());
    let next = move |hub: &Arc<Hub>| dispatch::run(hub, &owner, Some(&thread));
    let left = matches!(outcome, Outcome::Waiting { .. });
    let unsaved = outcome.clone();
    let mut goes_on = false;
    let mut settled = None;
    let mut asked = None;
    let mut hung_on = None;
    let mut prior = None;
    let ended = tasks::change(hub, bot, |tasks| {
        if let Some(first) = thread::waiting(&hub.store, &cfg.id).first() {
            goes_on = true;
            hung_on = tasks::of_thread(tasks, &cfg.id).and_then(|task| task.settling).filter(|_| hung);
            // An explicit steer joins the delegation. A separate typed turn has its own
            // destination. Save the preceding report before it can see any of those words.
            if direct_input(&first.data) && !matches!(outcome, Outcome::Stopped | Outcome::Waiting { .. }) {
                prior = before_direct(hub, tasks, &cfg.id, outcome);
            }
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
                    // A run's result may be nothing (`(pass)`); reopened, it reports as the bot's own work does.
                    && (!task.source.is_routine() || sources::run_over(task))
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
        let mut ended = end_claimed(hub, tasks, &cfg.id, outcome);
        stamp_report(hub, &cfg.id, tasks, &mut ended);
        Ok(ended)
    });
    if ended.is_ok()
        && let Some(task) = prior
    {
        deliver(hub, bot, &task);
    }
    if let Some(why) = settled {
        settled_event(hub, cfg, why, "asked");
    }
    if let Some(settling) = hung_on {
        settled_event(hub, cfg, settling.why, "hung");
    }
    if let (Some(why), Ok(Some((task, _)))) = (asked, &ended) {
        let action = match (task.status, task.failure) {
            (Status::Done, _) => "reported",
            (_, Some(Failure::NoReport)) if hung => "hung",
            (_, Some(Failure::NoReport)) => "no_report",
            _ => "ended",
        };
        settled_event(hub, cfg, why, action);
    }
    // Its turn may have opened or changed a pull request.
    pull::refresh(hub, bot, &cfg.id, pull::TURN_EVERY);
    match ended {
        Ok(Some(over)) => close(hub, bot, over, next),
        Ok(None) => {
            next(hub);
        }
        Err(error) => {
            host_error!(hub, "couldn't save a task's end", error: &error, thread = %cfg.id);
            finish_later(hub, cfg, unsaved, again);
            next(hub);
        }
    }
    // Its agent stays for the request it was just sent, as for the work it left running.
    goes_on && (left || settled.is_some())
}

/// The end of thread `cfg`'s task couldn't be saved, so its bot would never hear of it: tried again after the first of
/// `again`, unless a turn of the thread ran since, whose end is its task's.
fn finish_later(hub: &Arc<Hub>, cfg: &BotConfig, outcome: Outcome, again: &'static [Duration]) {
    let Some((wait, later)) = again.split_first() else { return };
    // Unit tests drive the box without a runtime: they have no later.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let (weak, cfg, last) = (Arc::downgrade(hub), cfg.clone(), hub.runtime(&cfg.id).ended);
    runtime.spawn(async move {
        tokio::time::sleep(*wait).await;
        let Some(hub) = weak.upgrade() else { return };
        let busy = dispatch::thread_state(&hub, &cfg.id, None) == dispatch::ThreadState::Busy;
        if !busy && hub.runtime(&cfg.id).ended == last {
            finish(&hub, &cfg, outcome, later);
        }
    });
}

/// Side session `cfg` has nothing left to do for now: its round goes on, and the worktree it worked in, when its thread's
/// work is over, is looked over ([`worktree::over`]).
fn side_rests(hub: &Arc<Hub>, cfg: &BotConfig) {
    if let Some((page, side)) = chats::place(&cfg.id) {
        rounds::rested(hub, page, side);
    }
    if cfg.is_thread_side() && is_worktree(&cfg.cwd) {
        dispatch::run(hub, cfg.owner(), Some(&cfg.id));
    }
}

/// Thread `cfg`'s task still works, but nothing of it runs or waits any more (`why`): the host asks it for its report
/// once ([`phase::Phase::Settling`]); its task fails if none comes by [`phase::SETTLE_DEADLINE_MS`]. Once only: a
/// thread asked already isn't asked again. Whether it was asked now. A side's fork on a page is asked by its round
/// (`rounds::rested`), which has no report to wait for.
pub fn settle(hub: &Arc<Hub>, cfg: &BotConfig, why: SettleWhy) -> bool {
    let Some(bot) = cfg.thread_of.as_deref().filter(|_| cfg.in_box()) else {
        side_rests(hub, cfg);
        return false;
    };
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
        Ok(asked) => {
            if asked {
                settled_event(hub, cfg, why, "asked");
            }
            asked
        }
        Err(error) => {
            host_error!(hub, "couldn't ask a thread for its report", error: &error, thread = %cfg.id);
            false
        }
    }
}

/// The report thread `thread` of `bot` was asked for (`settle`) didn't come by its deadline: its task fails
/// (`NoReport`), with what it said along the way, unless a turn of it began or it reported meanwhile.
fn overdue(hub: &Arc<Hub>, bot: &str, thread: &str) {
    let ended = tasks::change(hub, bot, |tasks| {
        let late = tasks::of_thread(tasks, thread)
            .and_then(|task| task.settling)
            .filter(|s| s.overdue(phase::busy(hub, thread), now_ms()));
        let Some(settling) = late else { return Ok(None) };
        let mut over = end_claimed(hub, tasks, thread, Outcome::Done(None));
        stamp_report(hub, thread, tasks, &mut over);
        Ok(over.map(|over| (over, settling.why)))
    });
    match ended {
        Ok(Some((over, why))) => {
            if let Ok(Some(row)) = hub.store.bot(thread) {
                settled_event(hub, &row.config, why, "overdue");
            }
            let (owner, thread) = (bot.to_owned(), thread.to_owned());
            close(hub, bot, over, move |hub| dispatch::run(hub, &owner, Some(&thread)));
        }
        Ok(None) => {}
        Err(error) => {
            host_error!(hub, "couldn't end a task whose report never came", error: &error, thread);
        }
    }
}

/// Whether `thread`'s turn still hangs where the watch found it, its transcript last changed at `step`: then its end
/// fails the task (`NoReport`, [`finished`]), with what it said along the way. Asked by its actor as it stops the turn
/// (`Cmd::StopHung`), so a step or a card that came meanwhile keeps it going.
pub(crate) fn hung_at(hub: &Hub, thread: &str, step: i64) -> bool {
    let hung = phase::reporting(hub, thread) && watch::last_step(hub, thread) == Some(step);
    if hung {
        tracing::warn!(thread, "a thread's turn hung instead of reporting: stopping it");
        hub.work.hung.locked().insert(thread.to_owned());
    }
    hung
}

/// Thread `cfg`'s reopened turn has started its agent prompt: a failure from here on fails the task instead of keeping
/// its earlier done state.
pub fn round_started(hub: &Hub, cfg: &BotConfig) {
    let Some(bot) = cfg.thread_of.as_deref() else { return };
    if task_of(&hub.store, cfg).is_none_or(|t| t.prior_done.is_none()) {
        return;
    }
    let cleared = tasks::change(hub, bot, |tasks| {
        if let Some(task) = tasks::of_thread_mut(tasks, &cfg.id) {
            task.prior_done = None;
        }
        Ok(())
    });
    if let Err(error) = cleared {
        tracing::warn!(thread = %cfg.id, error = format!("{error:#}"), "couldn't clear a reopened task's prior done state");
    }
}

/// Whether thread `cfg` works in a worktree of one of its bot's tasks that went or is on its way out, whose folder may
/// still be there. Asked as its turn starts, under the lock that one is taken to be removed under
/// (`worktree::claim_removal`): either this sees it go, or that sees a side session at work there.
pub fn leaves_worktree(hub: &Hub, cfg: &BotConfig) -> bool {
    let Some(bot) = cfg.thread_of.as_deref().filter(|_| is_worktree(&cfg.cwd)) else { return false };
    let _g = hub.work.boxes.locked();
    tasks::load(&hub.store, bot).iter().filter_map(|t| t.worktree.as_ref()).any(|w| w.leaves(&cfg.cwd))
}

/// Moves the thread that `cfg` is, or speaks for, back to the folder of the task it works on or worked on last, when that
/// folder exists: its worktree's disappeared on disk. Returns the new working folder if moved.
pub fn back_to_task_folder(hub: &Hub, cfg: &BotConfig) -> Option<String> {
    let bot = cfg.thread_of.as_deref()?;
    let owner = hub.store.bot(bot).ok().flatten()?.config;
    let mut thread = hub.store.bot(cfg.thread_id()).ok().flatten().map_or_else(|| cfg.clone(), |row| row.config);
    let folder = shown_task(&hub.store, &thread)?.folder(&owner);
    if folder == cfg.cwd || !std::path::Path::new(&folder).is_dir() {
        return None;
    }
    thread.cwd.clone_from(&folder);
    // A side session takes its thread's folder at its next turn (`group::chats::sync`).
    let saved = {
        let _g = hub.emit_lock.locked();
        hub.store.save_bot(&thread)
    };
    if let Err(error) = saved {
        tracing::warn!(thread = %cfg.id, error = format!("{error:#}"), "couldn't move a thread back to its task folder");
        return None;
    }
    Some(folder)
}

/// Whether thread `cfg` still works on a task of its bot's.
pub fn works_on(store: &Store, cfg: &BotConfig) -> bool {
    task_of(store, cfg).is_some()
}

/// Posts the host's request for thread `cfg`'s report (`why`) in its thread. Whether it could.
fn ask_for_report(hub: &Arc<Hub>, cfg: &BotConfig, why: SettleWhy) -> bool {
    let data = host_message(hub, cfg, prompts::settle(why));
    if let Err(error) = thread::post_to(hub, cfg, data) {
        host_error!(hub, "couldn't ask a thread for its report", error: &error, thread = %cfg.id);
        return false;
    }
    true
}

/// The host's message to thread `cfg` (as its thread shows it, then as its agent hears it), held as the turn it
/// follows was.
fn host_message(hub: &Hub, cfg: &BotConfig, (said, told): (String, String)) -> Value {
    let mut data = json!({"text": said, "from": "host", crate::chat::prompt::TOLD: told});
    level::stamp_hold(&mut data, hub.ceilings.held(&cfg.id));
    data
}

/// The host's request that thread `cfg` go on with the turn its agent began by itself, which no agent could answer
/// now: kept while the turn runs, whose level it carries, and posted once one can (`agent::fallback::resend`).
pub fn go_on_request(hub: &Hub, cfg: &BotConfig) -> Value {
    host_message(hub, cfg, prompts::go_on())
}

/// `thread_settled`: what came of the host's request for thread `cfg`'s report (`action`: `asked`, `reported`,
/// `no_report`, `ended` otherwise (failed, stopped), `background` when the asked turn left work running instead,
/// `overdue` when its deadline passed, `hung` when the turn that should have given it made no progress and was stopped).
fn settled_event(hub: &Hub, cfg: &BotConfig, why: SettleWhy, action: &str) {
    let properties = json!({"action": action, "why": why, "agent": cfg.backend});
    analytics::capture(hub, Event::ThreadSettled, properties.as_object().cloned().unwrap_or_default());
}

/// A task that just ended, with its worktree when that is to be looked over before its report says where the
/// work is.
type Over = (Task, Option<Worktree>);

/// The report of a task that `thread` just ended says what its last turn leaves with it ([`Report::left_by`]): both the
/// returned snapshot's and the saved box row's.
fn stamp_report(hub: &Hub, thread: &str, tasks: &mut [Task], ended: &mut Option<Over>) {
    let Some((task, _)) = ended.as_mut() else { return };
    // What the user asked in the thread itself leaves none: one that still waits there is an earlier round's.
    let Some(at) = task.report.as_ref().map(|report| report.at) else { return };
    left_by(hub, thread, task, at);
    if let Some(saved) = tasks.iter_mut().find(|t| t.id == task.id) {
        left_by(hub, thread, saved, at);
    }
}

/// [`Report::left_by`] for each report of the round of `task` that ended `at`.
fn left_by(hub: &Hub, thread: &str, task: &mut Task, at: i64) {
    let round = task.earlier.iter_mut().chain(&mut task.report).filter(|report| report.at == at);
    round.for_each(|report| report.left_by(hub, thread));
}

/// The actor keeps its seat, folder and session for the user's queued turn.
/// Only the delegated round closes. Recovery can still find its unacknowledged report.
fn before_direct(hub: &Hub, tasks: &mut [Task], thread: &str, outcome: Outcome) -> Option<Task> {
    let active = tasks::of_thread_mut(tasks, thread)?;
    if !active.source.is_bot() || active.kind != Kind::Work || active.reply_to == tasks::ReplyTo::Thread {
        return None;
    }
    let mut snapshot = active.clone();
    let mut prior = end(std::slice::from_mut(&mut snapshot), thread, outcome)?;
    if let Some(at) = prior.report.as_ref().map(|report| report.at) {
        left_by(hub, thread, &mut prior, at);
    }
    (active.report, active.earlier) = (prior.report.clone(), prior.earlier.clone());
    active.told.clear();
    active.reply_to = tasks::ReplyTo::Thread;
    active.restarted = true;
    active.new_round();
    Some(prior)
}

/// The outside app that started `bot`'s task `id` is about to stop its thread's turn.
pub fn stopped_by_app(hub: &Hub, bot: &str, id: &str) -> Result<()> {
    tasks::change(hub, bot, |tasks| {
        // One that ended meanwhile was stopped by someone else, which stands.
        let task = tasks::find(tasks, id)?;
        if !task.status.ended() {
            task.stopped_by = Some(Party::App);
        }
        Ok(())
    })
}

/// [`end`], with the ended task's worktree claimed, but for one that a side session of `thread` still answers in: that is
/// looked over once it is done ([`side_rests`]).
fn end_claimed(hub: &Hub, tasks: &mut [Task], thread: &str, outcome: Outcome) -> Option<Over> {
    let mut task = end(tasks, thread, outcome)?;
    let used = task.worktree.is_some() && dispatch::sides_work(hub, thread, None);
    let worktree = if used { None } else { worktree::claim(tasks, &task.id) };
    // Held for the work that follows it, but its thread removed it: its report says so, not that work goes on there.
    if worktree.is_none()
        && let Some(held) = tasks.iter_mut().find(|i| i.id == task.id).and_then(|i| i.worktree.as_mut())
        && worktree::gone_meanwhile(held)
    {
        task.worktree = Some(held.clone());
    }
    Some((task, worktree))
}

/// `bot`'s task ended: its worktree is looked over if it has one to, it says so and its result goes where its
/// source reads it ([`ended`]), and `then` follows.
fn close(hub: &Arc<Hub>, bot: &str, (task, worktree): Over, then: impl FnOnce(&Arc<Hub>) + Send + 'static) {
    // A worktree on another computer is handed on to the work that follows this task, which looks it over at its end.
    let followed =
        tasks::load(&hub.store, bot).iter().any(|t| !t.status.ended() && t.after.as_deref() == Some(&task.id));
    if !followed {
        crate::remote_work::folder::leave(hub, bot, task.setup.remote.as_ref());
    }
    let Some(worktree) = worktree else {
        // One its thread removed meanwhile (`end_claimed`) takes its dev servers along.
        if let Some(gone) = task.worktree.as_ref().filter(|w| w.left == Left::Gone) {
            worktree::end_servers_in(hub, gone);
        }
        ended_with(hub, bot, &task, true);
        return then(hub);
    };
    let owner = bot.to_owned();
    worktree::settle_then(hub, bot, &task.id.clone(), worktree, Some(leftovers::When::TaskEnd), move |hub| {
        // Only the worktree changed for this round. A newer round may already have a different recipient.
        let mut task = task;
        let reopened = tasks::load(&hub.store, &owner).into_iter().find(|i| i.id == task.id).is_some_and(|saved| {
            task.worktree = saved.worktree;
            !saved.status.ended()
        });
        ended_with(hub, &owner, &task, !reopened);
        then(hub);
    });
}

/// Ends the task `thread` works on, in `tasks`. None: it has none (stopped, or it gave way), or a host restart or a
/// lost thread cut it off for the first time and it waits again.
fn end(tasks: &mut [Task], thread: &str, outcome: Outcome) -> Option<Task> {
    let front = tasks::front(tasks);
    let task = tasks::of_thread_mut(tasks, thread)?;
    let progress = task.progress.take();
    let prior_done = task.prior_done.take();
    // A finished task that was reopened and couldn't start stays done with its earlier result; the failed start is
    // reported on its own in plain words to whoever sent the words.
    if let Some(prior) = prior_done {
        let not_started = match &outcome {
            Outcome::Failed(Failure::Start, why) => Some((why.as_str(), false)),
            Outcome::Undispatched(why) => Some((why.as_str(), true)),
            _ => None,
        };
        if let Some((why, dispatch)) = not_started {
            let detail = why.strip_prefix(NOT_STARTED).unwrap_or(why).to_owned();
            let reason = if dispatch {
                "dispatch"
            } else if detail.starts_with("folder ") && detail.ends_with(" does not exist") {
                "missing_folder"
            } else {
                "start"
            };
            task.status = Status::Done;
            task.ended_at = prior.ended_at.or_else(|| Some(now_ms()));
            task.result = prior.result;
            task.failure = None;
            task.undispatched = false;
            task.resume_failed = Some(tasks::ResumeFailed { detail: detail.clone(), reason });
            if task.reply_to == tasks::ReplyTo::Thread {
                task.told.clear();
                return Some(Task { report: None, ..task.clone() });
            }
            let report = Report {
                task: task.id.clone(),
                title: task.title.clone(),
                outcome: Err(detail),
                hops: task.hops,
                worktree: None,
                told: std::mem::take(&mut task.told),
                level: None,
                stayed_done: true,
                at: now_ms(),
                from: AskedFrom::default(),
            };
            task.came_to(Some(report));
            return Some(task.clone());
        }
    }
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
                None if task.source.is_routine() && !sources::run_over(task) && task.settling.is_none() => {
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
    // The app that started the thread said so before it stopped the turn (`stopped_by_app`); anyone else is the user.
    task.stopped_by = (status == Status::Stopped).then(|| task.stopper());
    task.ended_at = Some(now_ms());
    task.result = result.as_ref().map(|r| r.clone().unwrap_or_else(|why| why)).filter(|r| !r.is_empty());
    task.failure = failure;
    if task.reply_to == tasks::ReplyTo::Thread {
        // Leave any earlier, unacknowledged report in the box for recovery. This round delivers nothing.
        task.told.clear();
        return Some(Task { report: None, ..task.clone() });
    }
    let report = result.map(|outcome| Report {
        task: task.id.clone(),
        title: task.title.clone(),
        outcome,
        hops: task.hops,
        worktree: None,
        told: std::mem::take(&mut task.told),
        level: None,
        stayed_done: false,
        at: now_ms(),
        from: AskedFrom::default(),
    });
    task.came_to(report);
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
    if task.reply_to == tasks::ReplyTo::Thread {
        // A direct follow-up reopens its task (`restarted`): one tried again from its brief reports to its chat.
        properties["directReply"] = match (task.restarted, task.report.is_some()) {
            (false, _) => "tried_again",
            (true, true) => "unexpected_report",
            (true, false) => "thread",
        }
        .into();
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
        Some(Left::Kept) => properties["kept"] = true.into(),
        Some(Left::Gone) => properties["worktreeGone"] = true.into(),
        Some(Left::InUse | Left::Settling | Left::Removing | Left::Removed) | None => {}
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

/// Sends what `task` came to where its source reads it: the bot's own work, to its side of the conversation it was
/// handed out in, a group too, else of the one with the thread (`chat::rounds`); a routine run, as the routine's message there, and once that was posted, as the bot's own
/// work (a message reopened it, `sources::run_over`); a thread the user started, nowhere (they read it there). A
/// report that can't be handed on stays on its task for the next host start.
fn deliver(hub: &Hub, bot: &str, task: &Task) {
    let reports = task.last_reports();
    if !task.source.is_bot() && !sources::run_over(task) {
        if sources::deliver(hub, bot, task) {
            // Nothing of the bot's takes a turn for it: it has arrived.
            reported(hub, bot, &reports);
        }
        return;
    }
    for report in &reports {
        hand_on(hub, bot, task, &as_now(task, report));
    }
}

/// `report` of `task` goes to the one place it is for ([`deliver`]).
fn hand_on(hub: &Hub, bot: &str, task: &Task, report: &Report) {
    let chat = report.from.chat.clone();
    let page = match chat.group() {
        Some(page) => Some(page.id.clone()),
        None => with_thread(hub, bot, task),
    };
    if let Some(page) = &page {
        if chat.is_own()
            && let Err(error) = outcome::reported(hub, page, task, report)
        {
            tracing::warn!(error = format!("{error:#}"), "couldn't record the thread report");
            return;
        }
        if rounds::report(hub, bot, page, report) {
            return;
        }
    }
    conclusion::report_home(hub, bot, page.as_deref(), report);
}

/// The page `bot`'s fork looks at `task` on while it works: the one it was handed out from, else that of the two.
fn page_of(hub: &Hub, bot: &str, task: &Task) -> Option<String> {
    let page = task.chat.group().filter(|room| conversation::get(&hub.store, &room.id).is_some());
    page.map_or_else(|| with_thread(hub, bot, task), |page| Some(page.id.clone()))
}

/// The conversation of `bot` with the thread that worked on its `task`.
fn with_thread(hub: &Hub, bot: &str, task: &Task) -> Option<String> {
    let opened = conversation::handed(hub, bot, task.thread.as_deref()?, &task.id);
    let opened = opened.inspect_err(|error| {
        tracing::warn!(task = task.id, error = format!("{error:#}"), "couldn't open a thread's conversation");
    });
    opened.ok().map(|page| page.id)
}

/// `thread`'s task ended (at `ended_at`) or was set aside: what it waited on goes unanswered (its question to its bot,
/// another bot's answer, its open choice card), and what others asked it too: its side sessions stop.
fn task_over(hub: &Hub, thread: &str, ended_at: Option<i64>) {
    rounds::task_over(hub, thread);
    // Its actor may be gone already: then nothing of it waits.
    let _ = hub.send_cmd(thread, Cmd::TaskOver);
    told_over(hub, thread, ended_at);
}

/// What others asked `thread` (`asks`) for its task that ended goes unanswered, and so does what it asked itself that
/// nobody took up; its side sessions stop, but for one that still answers whoever has it work. A task that followed it
/// there may work already (its worktree was looked over first): what that one was asked since `ended_at` stays. Both are
/// picked here, so nothing that comes later is.
fn told_over(hub: &Hub, thread: &str, ended_at: Option<i64>) {
    let (Ok(runtime), Some(hub)) = (tokio::runtime::Handle::try_current(), hub.me()) else { return };
    let followed = ended_at.filter(|_| {
        hub.store.bot(thread).ok().flatten().is_some_and(|row| thread_works(&hub.store, row.config.owner(), thread))
    });
    let until = followed.unwrap_or_else(now_ms);
    let unanswered = rounds::asked_of(&hub, thread, until);
    let sides = sides_until(&hub, thread, until, followed.is_some());
    let thread = thread.to_owned();
    // Off the box's lock, which this may be called under and which telling whoever asked takes.
    runtime.spawn_blocking(move || {
        rounds::asked_for_nothing(&hub, &thread, until);
        for question in &unanswered {
            rounds::end(&hub, &question.id, &End::cut(question, Reason::Over));
        }
        for side in sides {
            let _ = hub.stop_bot(&side);
        }
    });
}

/// Runs `run` while every box is locked.
#[cfg(test)]
pub(crate) fn with_boxes_held<T>(hub: &Hub, run: impl FnOnce() -> T) -> T {
    let _g = hub.work.boxes.locked();
    run()
}

/// `thread`'s side sessions whose turn began by `until` (ms), apart from those that answer whoever has it work.
/// `followed`: another task works on it since, so one with no turn yet may be about to begin that one's and isn't among
/// them.
fn sides_until(hub: &Hub, thread: &str, until: i64, followed: bool) -> Vec<String> {
    let owed = owed_outside(hub, thread);
    let sides = conversation::of(&hub.store, thread).into_iter();
    sides
        // A finished-work query is independent of the lifetime of a later task.
        .filter(|id| !conversation::get(&hub.store, id).is_some_and(|talk| conversation::own_work(hub, &talk)))
        .filter(|id| !owed.contains(id))
        .map(|talk| chats::id(&talk, thread))
        .filter(|side| hub.has_actor(side))
        .filter(|side| hub.runtime(side).started_at.map_or(!followed, |at| at <= until))
        .collect()
}

/// The pages on which `thread` still owes the outside party that started it an answer: the end of its work leaves that
/// standing ([`rounds::asked_of`]). None once the work was stopped, which stops what its side sessions do as well.
fn owed_outside(hub: &Hub, thread: &str) -> HashSet<String> {
    let task = hub.store.bot(thread).ok().flatten().and_then(|row| shown_task(&hub.store, &row.config));
    if task.is_some_and(|task| task.status == Status::Stopped) {
        return HashSet::new();
    }
    rounds::unanswered(hub, thread).into_iter().filter(|q| q.via == Via::OwnThread).map(|q| q.page).collect()
}

/// `task` of `bot` ended: says so (`work_finished`), and its result goes where its source reads it.
fn ended(hub: &Hub, bot: &str, task: &Task) {
    ended_with(hub, bot, task, true);
}

fn ended_with(hub: &Hub, bot: &str, task: &Task, close_thread: bool) {
    if close_thread && let Some(thread) = &task.thread {
        task_over(hub, thread, task.ended_at);
    }
    let thread = task.thread.as_deref().and_then(|thread| hub.store.bot(thread).ok().flatten());
    let agent = thread.as_ref().map(|thread| thread.config.backend.as_str());
    analytics::capture(hub, Event::WorkFinished, finished_properties(task, agent));
    if let Some(failed) = &task.resume_failed {
        let properties = json!({"reason": failed.reason, "stayedDone": true});
        analytics::capture(hub, Event::WorkResumeFailed, properties.as_object().cloned().unwrap_or_default());
    }
    if task.reply_to == tasks::ReplyTo::Thread {
        return;
    }
    deliver(hub, bot, task);
    if task.report.is_some() || !task.source.is_bot() {
        return;
    }
    // Stopped, with nothing for its bot to tell: whoever is in the chat it was started from still sees it end, and what
    // it was for ends too.
    if let Some(from) = task.chat.group() {
        group::work::ended(hub, bot, from, &task.id, &task.title, group::work::Line::Stopped, None);
    }
    called_off(hub, task, &format!("its thread \"{}\" was stopped", task.title));
}

/// `task` ended without a report (`why`): the questions it was for don't wait for it any more.
fn called_off(hub: &Hub, task: &Task, why: &str) {
    for question in task.asked_from.iter().filter_map(|place| place.question.as_ref()) {
        rounds::work_over(hub, question, Some(why));
    }
}

/// A deleted bot's box goes with it, and the apps its threads still owed an answer (`Task::asked`) hear so.
pub fn forget(hub: &Hub, bot: &str) {
    let tasks = tasks::forget(hub, bot);
    outcome::deleted(hub, &tasks);
    worktree::leave(None, &tasks);
    plain::forget_folders(&tasks);
    plan::forget(&tasks);
    archive::forget(hub, bot);
    hub.work.rings.forget(bot);
}

/// `bot`'s tasks that ended over [`KEEP_MS`] ago leave its box for the archive, once their last report was read and
/// their thread answered what it was asked (its side session finds it in the box).
fn age(hub: &Hub, bot: &str) {
    let now = now_ms();
    let aged = tasks::change(hub, bot, |tasks| {
        // An open plan stays until the user starts work from it or ends it.
        let told = |i: &Task| !plan::is_open(i) && i.unread().next().is_none();
        let answered = |i: &Task| i.thread.as_deref().is_none_or(|t| rounds::unanswered(hub, t).is_empty());
        let old = |i: &Task| told(i) && i.ended_at.is_some_and(|at| now - at > KEEP_MS) && answered(i);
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
        host_error!(hub, "couldn't archive a bot's old threads", error: &error, bot);
    }
}

/// These reports on `bot`'s work arrived: the bot's turn for them is over (they reached the user, from the bot or as the
/// chat's own notice), or they went where a routine's go. One that came from the same task since is still to be read.
pub fn reported(hub: &Hub, bot: &str, delivered: &[Report]) {
    let cleared = tasks::change(hub, bot, |tasks| {
        for task in tasks {
            task.report = task.report.take().filter(|report| !delivered.contains(report));
            task.earlier.retain(|report| !delivered.contains(report));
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
    let asked = rounds::waited_for(hub);
    for bot in &bots {
        if !lives(bot) {
            forget(hub, bot);
        } else if let Err(error) = pick_up(hub, bot, &asked) {
            host_error!(hub, "couldn't pick up a bot's work", error: &error, bot);
        }
    }
    sources::settle_runs(hub);
    worktree::tidy(hub);
    archive::prune(hub);
    archive::look_daily(hub);
}

/// `bot`'s box at host start: its threads resume the turns the last process cut off, a task whose thread can't ends,
/// and the reports that never arrived are sent again. `asked`: the tasks whose thread waits for another bot's answer.
fn pick_up(hub: &Arc<Hub>, bot: &str, asked: &HashSet<String>) -> Result<()> {
    age(hub, bot);
    let (resumed, idle, failed, undelivered, recheck) = tasks::change(hub, bot, |tasks| {
        let recheck = worktree::recheck(tasks);
        // The last process was to give a thread the words that take its work up again, and hadn't: it waits as before.
        let waits = |i: &&mut Task| i.status == Status::Working && (i.paused || i.later.iter().any(|l| l.waits));
        for task in tasks.iter_mut().filter(waits) {
            task.status = Status::Waiting;
        }
        // A thread's actor resumes the turn the last process cut off, or takes over the agent it left running (in
        // the background, which the task waits on), or waits on for another bot's answer (`rounds::restore`) or for a
        // limit or the network (`fallback::resend`, armed again after this); when it won't, nothing of the thread runs.
        let working = tasks.iter().filter(|i| i.status == Status::Working && i.thread.is_some());
        let (resumed, cut_off): (Vec<&Task>, Vec<&Task>) = working.partition(|i| {
            let thread = i.thread.as_deref().unwrap_or_default();
            asked.contains(&i.id)
                || crate::agent::bot::resumable(&hub.store, thread)
                || crate::agent::shim::left_running(&hub.store, thread)
                || crate::agent::fallback::resend::waits(&hub.store, thread)
        });
        let threads = |of: Vec<&Task>| of.into_iter().filter_map(|i| i.thread.clone()).collect::<Vec<_>>();
        let (resumed, cut_off) = (threads(resumed), threads(cut_off));
        // Every thread no actor starts for here: cut off, or its task ended (a plan thread left open); read
        // before a cut-off task that starts again is set aside, which takes its thread off it.
        let mut idle: Vec<String> =
            tasks.iter().filter_map(|i| i.thread.clone()).filter(|thread| !resumed.contains(thread)).collect();
        idle.sort();
        idle.dedup();
        // The reports that never arrived, each with its task, before this start's own are added.
        let with =
            |task: &Task, report: &Report| Task { report: Some(report.clone()), earlier: Vec::new(), ..task.clone() };
        let undelivered: Vec<Task> = tasks.iter().flat_map(|i| i.unread().map(move |report| with(i, report))).collect();
        let failed: Vec<Over> = cut_off
            .iter()
            .filter_map(|thread| end_claimed(hub, tasks, thread, Outcome::Failed(Failure::Restart, CUT_OFF.into())))
            .collect();
        Ok((resumed, idle, failed, undelivered, recheck))
    })?;
    // No actor of theirs starts here to take a press on the card they left open (`Actor::reopen_card`).
    for thread in &idle {
        crate::chat::decision::expire_idle(hub, bot, thread);
    }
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
    for task in &undelivered {
        deliver(hub, bot, task);
    }
    for over in failed {
        close(hub, bot, over, |_| {});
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
        if crate::agent::bot::resumable(&hub.store, &cfg.id)
            || thread::unheard(&hub.store, &cfg.id)
            || crate::agent::fallback::resend::waits(&hub.store, &cfg.id)
        {
            return Ok(false);
        }
        let why = task.settling.map_or(SettleWhy::Invalid, |s| s.why);
        task.settling = Some(Settling::now(why));
        Ok(ask_for_report(hub, cfg, why))
    });
    if let Err(error) = asked {
        host_error!(hub, "couldn't ask a thread for its report again", error: &error, thread = %cfg.id);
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
    use std::time::Duration;

    use super::*;
    use crate::chat::team::Hold;

    /// Thread `thread-1` of `b1`, whose store is on a disk where something else gets at it too.
    fn thread_on_disk() -> (Arc<Hub>, BotConfig, rusqlite::Connection) {
        let dir = std::env::temp_dir().join(format!("codync-work-cause-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let db = dir.join("t.db");
        let identity = crate::remote::identity::Identity::load_or_create(&dir).expect("an identity");
        let hub = Hub::new(Store::open(&db).expect("a store"), "cause-test".into(), identity, "test".into(), 0);
        let cfg = crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg };
        hub.store.save_bot(&thread).expect("saved");
        (hub, thread, rusqlite::Connection::open(&db).expect("open"))
    }

    /// A box that won't save says what SQLite ran into, never only that it failed (`HostError` `cause`).
    #[test]
    fn a_task_end_that_wont_save_is_reported_with_its_cause() {
        let (hub, thread, disk) = thread_on_disk();
        disk.execute_batch("ALTER TABLE kv RENAME TO kv_gone").expect("broken");

        finished(&hub, &thread, Outcome::Done(Some("All green.".into())));

        let reports = hub.analytics.take_reports();
        let report =
            reports.iter().find(|r| r.value == "couldn't save a task's end").expect("the failure was reported");
        assert_eq!(report.cause, Some("sqlite:error"));
    }

    /// Nothing else would tell its bot for an hour, and then only that the work was lost.
    #[tokio::test(start_paused = true)]
    async fn a_task_end_that_wont_save_is_saved_once_it_can_be() {
        let (hub, thread, disk) = thread_on_disk();
        put_working_for_test(&hub.store, "b1", "thread-1");
        disk.execute_batch("ALTER TABLE kv RENAME TO kv_gone").expect("broken");
        finished(&hub, &thread, Outcome::Done(Some("All green.".into())));
        // Tried once more meanwhile, in vain too.
        tokio::time::sleep(Duration::from_secs(5)).await;
        disk.execute_batch("ALTER TABLE kv_gone RENAME TO kv").expect("whole again");
        let task = || tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(task().status, Status::Working);

        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!((task().status, task().result.as_deref()), (Status::Done, Some("All green.")));
    }

    /// What its thread has come to since is the task's end, not what couldn't be saved.
    #[tokio::test(start_paused = true)]
    async fn a_task_end_that_wouldnt_save_is_let_go_once_its_thread_goes_on() {
        use crate::hub::BotStatus;
        for (since, status, ended) in [("its next turn runs", BotStatus::Working, 1), ("one ended", BotStatus::Idle, 2)]
        {
            let (hub, thread, disk) = thread_on_disk();
            let _actor = hub.attach_bot_for_test("thread-1");
            put_working_for_test(&hub.store, "b1", "thread-1");
            let turn = |status, ended| hub.set_runtime("thread-1", |r| (r.status, r.ended) = (status, Some(ended)));
            turn(BotStatus::Idle, 1);
            disk.execute_batch("ALTER TABLE kv RENAME TO kv_gone").expect("broken");
            finished(&hub, &thread, Outcome::Done(Some("All green.".into())));
            disk.execute_batch("ALTER TABLE kv_gone RENAME TO kv").expect("whole again");
            turn(status, ended);
            tokio::time::sleep(Duration::from_secs(5)).await;
            assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Working, "{since}");
        }
    }

    /// A thread's task ended and the one that follows it works there before the first one's end is handed on (its
    /// worktree was looked over): only what the ended one was told goes unanswered, and only its side turns stop.
    #[tokio::test]
    async fn a_tasks_end_leaves_what_the_task_that_followed_it_was_told() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let thread = |id: &str| BotConfig { thread_of: Some("b1".into()), ..bot(id, "Mika", "/nowhere") };
        let told = thread("thread-1");
        hub.store.save_bot(&told).expect("saved");
        let side = |other: &str| {
            let other = thread(other);
            hub.store.save_bot(&other).expect("saved");
            let talk = conversation::between(&hub, &other, conversation::Side::Bot(&told)).expect("made");
            chats::id(&talk.id, "thread-1")
        };
        let (old, new, idle) = (side("thread-2"), side("thread-3"), side("thread-4"));
        for (side, at) in [(&old, Some(50)), (&new, Some(150)), (&idle, None)] {
            hub.list_ended_actor(side);
            hub.set_runtime(side, |rt| rt.started_at = at);
        }
        let row = |id: &str, status: &str| {
            json!({"id": id, "title": id, "brief": "x", "status": status, "order": 1, "createdAt": 0, "startedAt": 1,
                "thread": "thread-1"})
        };
        let save = |tasks: Value| hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        let waits = |id: &str| hub.store.question(id).expect("read").expect("kept").waits();
        let ended = async |id: &str| {
            for _ in 0..200 {
                if !waits(id) {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            false
        };

        save(json!([row("a", "done"), row("b", "working")]));
        rounds::put_asked(&hub, "old", "thread-1", 50);
        rounds::put_asked(&hub, "new", "thread-1", 150);
        told_over(&hub, "thread-1", Some(100));
        assert!(ended("old").await, "the ended task was asked it");
        assert!(waits("new"), "the task that followed was");
        assert_eq!(sides_until(&hub, "thread-1", 100, true), std::slice::from_ref(&old));

        // Nothing works there: all it was told goes.
        save(json!([row("a", "done"), row("b", "done")]));
        told_over(&hub, "thread-1", Some(200));
        assert!(ended("new").await);
        assert_eq!(sides_until(&hub, "thread-1", 200, false).len(), 3);
    }

    /// The task `a` of `b1` that `thread-1` worked, which ended `status`, and the page of that thread with outside app
    /// `app`.
    fn ended_with_apps(status: &str) -> (Arc<Hub>, impl Fn(&str) -> String) {
        use crate::chat::calls::context::tests::{bot, folder, hub};
        let hub = hub();
        // Nothing takes up what is put on a page.
        hub.rounds.hold();
        hub.store.save_bot(&bot("b1", "Mika", &folder())).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", &folder()) };
        hub.store.save_bot(&thread).expect("saved");
        let task = json!([{"id": "a", "title": "a", "brief": "x", "status": status, "order": 1, "createdAt": 0,
            "startedAt": 1, "endedAt": 100, "thread": "thread-1", "source": {"kind": "user"}}]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &task.to_string()).expect("saved");
        let on = hub.clone();
        let page = move |app: &str| {
            let rule = crate::store::PeerRule::Sender { from: format!("app:{app}") };
            let app = conversation::Side::Peer { id: app, name: app, rule: &rule };
            conversation::between(&on, &thread, app).expect("made").id
        };
        (hub, page)
    }

    /// A thread's task ended while its side session answers what the app that started it asked: that is answered all the
    /// same, so its turn goes on, and only the one for another app stops. A Stop of the thread ends both.
    #[tokio::test]
    async fn a_tasks_end_leaves_the_side_session_that_answers_whoever_started_it() {
        for (status, stops) in [("done", false), ("failed", false), ("stopped", true)] {
            let (hub, page) = ended_with_apps(status);
            let (own, other) = (page("own"), page("other"));
            rounds::put_asked_on(&hub, "mine", ("thread-1", &own), Via::OwnThread, 50);
            rounds::put_asked_on(&hub, "theirs", ("thread-1", &other), Via::ToThread, 50);
            let [own, other] = [own, other].map(|page| chats::id(&page, "thread-1"));
            for side in [&own, &other] {
                hub.list_ended_actor(side);
            }
            let stopped = sides_until(&hub, "thread-1", 100, false);
            assert!(stopped.contains(&other), "{status}: another app's goes unanswered: {stopped:?}");
            assert_eq!(stopped.contains(&own), stops, "{status}: {stopped:?}");
        }
    }

    /// A thread's work ends while its side session still answers, or waits for the user to approve something for that: the
    /// worktree both work in isn't taken to be looked over yet.
    #[tokio::test]
    async fn a_tasks_end_leaves_the_worktree_its_side_session_works_in() {
        use crate::hub::BotStatus;
        let (hub, page) = ended_with_apps("working");
        let side = chats::id(&page("own"), "thread-1");
        hub.list_ended_actor(&side);
        let mut task = json!(tasks::load(&hub.store, "b1")[0]);
        task["worktree"] = json!({"branch": "codync/a", "path": "/w", "cwd": "/w", "base": "abc", "left": "inUse"});
        for (status, taken) in [(BotStatus::Working, false), (BotStatus::NeedsYou, false), (BotStatus::Idle, true)] {
            hub.set_runtime(&side, |rt| (rt.status, rt.started_at) = (status, Some(50)));
            let mut box_: Vec<Task> = serde_json::from_value(json!([task])).expect("tasks");
            let ended = end_claimed(&hub, &mut box_, "thread-1", Outcome::Done(Some("All green.".into())));
            let (ended, worktree) = ended.expect("its task ended");
            assert_eq!((ended.status, worktree.is_some()), (Status::Done, taken), "{status:?}");
        }
    }

    /// An ended thread's worktree is removed, and its side session still answers: in the task's folder, where the thread
    /// goes too, so the next question finds the side session there.
    #[test]
    fn a_side_session_whose_threads_worktree_went_works_in_the_tasks_folder() {
        for status in ["done", "stopped", "working"] {
            let (hub, page) = ended_with_apps(status);
            let gone = "/gone/worktree".to_owned();
            let thread = hub.store.bot("thread-1").expect("read").expect("saved").config;
            let folder = thread.cwd.clone();
            hub.store.save_bot(&BotConfig { cwd: gone.clone(), ..thread.clone() }).expect("saved");
            let side = BotConfig { id: chats::id(&page("own"), "thread-1"), cwd: gone, ..thread };
            assert_eq!(back_to_task_folder(&hub, &side).as_ref(), Some(&folder), "{status}");
            let thread = hub.store.bot("thread-1").expect("read").expect("saved").config;
            assert_eq!(thread.cwd, folder, "{status}");
            assert_eq!(back_to_task_folder(&hub, &BotConfig { cwd: thread.cwd, ..side }), None, "it is there");
        }
    }

    /// A question waits for the work handed out for it: while a thread is at it, and until its report was read. Once the
    /// user took the thread over, no report comes.
    #[test]
    fn a_question_waits_for_its_work_until_the_report_was_read() {
        let hub = crate::chat::calls::context::tests::hub();
        let save = |task: Value| {
            let mut row = json!({"id": "a", "title": "a", "brief": "x", "order": 1, "createdAt": 0, "askedFrom": [{"question": "q"}]});
            row.as_object_mut().expect("a row").extend(task.as_object().expect("fields").clone());
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([row]).to_string()).expect("saved");
        };
        let waits = |question: &str| works_for(&hub.store, "b1", question, &[]);
        save(json!({"status": "waiting"}));
        assert!(waits("q") && !waits("other"));
        save(json!({"status": "working", "replyTo": "thread"}));
        assert!(!waits("q"), "it answers the user in its thread");
        let report = |at: i64| {
            let outcome = json!({"Ok": "done"});
            json!({"task": "a", "title": "a", "outcome": outcome, "hops": 0, "at": at, "from": {"question": "q"}})
        };
        save(json!({"status": "working", "replyTo": "thread", "report": report(1)}));
        assert!(waits("q"), "the report from before they did is still on its way");
        save(json!({"status": "stopped", "earlier": [report(1)]}));
        assert!(waits("q"), "so is the one from before they stopped it");
        save(json!({"status": "working", "askedFrom": [{"question": "next"}], "report": report(1)}));
        assert!(waits("q") && waits("next"), "the thread goes on for another, which gets a report of its own");
        save(json!({"status": "stopped", "askedFrom": [{"question": "next"}], "earlier": [report(1)]}));
        assert!(waits("q") && !waits("next"), "none comes once the user stopped it");
        save(json!({"status": "done", "report": report(1)}));
        assert!(waits("q"));
        let read = [report_of(&hub.store, "b1", "a").expect("a report")];
        assert!(!works_for(&hub.store, "b1", "q", &read), "the turn that reads it waits for nothing else");
        // Told to go on, the thread is done again before that turn is over.
        save(json!({"status": "done", "report": report(2)}));
        assert!(works_for(&hub.store, "b1", "q", &read), "its next report is still to be read, whatever it says");
        reported(&hub, "b1", &read);
        let next = [report_of(&hub.store, "b1", "a").expect("nobody read that one yet")];
        reported(&hub, "b1", &next);
        assert!(!waits("q") && report_of(&hub.store, "b1", "a").is_none(), "it was read");
    }

    /// A thread that went on may have been done twice before its bot's chat had read either report.
    #[tokio::test]
    async fn at_host_start_every_report_nobody_has_read_goes_out_and_is_on_its_page_once() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("t1", "Mika", "/nowhere") };
        for cfg in [&bot("b1", "Mika", "/nowhere"), &thread] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let mut done = working("a", "t1");
        for (at, words, question) in [(1, "It builds.", None), (2, "It passes.", Some("q"))] {
            done.status = Status::Working;
            done.asked_from = vec![AskedFrom { question: question.map(str::to_owned), ..AskedFrom::default() }];
            end(std::slice::from_mut(&mut done), "t1", Outcome::Done(Some(words.into()))).expect("ended");
            let report = done.report.as_mut().expect("a report");
            assert_eq!(report.question(), question, "it says what it was made for");
            report.at = at;
        }
        hub.store.kv_set_json(&tasks::key("b1"), &[done]).expect("saved");
        for _host in 0..2 {
            pick_up(&hub, "b1", &HashSet::new()).expect("picked up");
        }
        let page = conversation::handed(&hub, "b1", "t1", "a").expect("a page").id;
        let said = hub.store.history(&page, i64::MAX, 20).expect("read");
        let reports = said.iter().filter(|e| e.data["exchange"] == "report");
        let mut reports: Vec<_> = reports.map(|e| (e.seq, e.data["text"].clone())).collect();
        reports.sort_by_key(|(seq, _)| *seq);
        assert_eq!(reports.into_iter().map(|(_, text)| text).collect::<Vec<_>>(), ["It builds.", "It passes."]);
    }

    /// A host that stops between giving a thread its place back and the words it goes on with: it goes on once
    /// there is one, the same run, not one that was cut off.
    #[tokio::test]
    async fn at_host_start_work_that_was_to_go_on_goes_on_as_the_same_run() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let mut thread = BotConfig { id: "t1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        for words in [None, Some("skip staging")] {
            let mut run = working("a", "t1");
            run.source = Source::Routine { id: "r".into(), run: "run".into() };
            (run.status, run.paused) = (Status::Waiting, true);
            if let Some(words) = words {
                later::note_waiting(&mut run, later::By::Bot, words);
            }
            thread::reopen(&hub, &cfg, &mut run, &mut thread).expect("it has its place");
            assert_eq!(run.status, Status::Working);
            hub.store.kv_set_json(&tasks::key("b1"), &[run]).expect("saved");
            pick_up(&hub, "b1", &HashSet::new()).expect("picked up");
            let run = tasks::load(&hub.store, "b1").remove(0);
            // A place is free, so it has that already.
            assert_eq!((run.status, run.thread.as_deref()), (Status::Working, Some("t1")), "{words:?}");
            assert!(!run.restarted && !run.paused && run.later.iter().all(|later| !later.waits), "{words:?}: {run:?}");
        }
    }

    #[test]
    fn at_host_start_a_task_ended_over_a_week_ago_leaves_the_box_for_the_archive() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        let (now, day) = (now_ms(), 24 * 60 * 60 * 1000);
        let ended = |id: &str, ago: i64| {
            json!({"id": id, "title": id, "brief": "x", "status": "done", "order": 0, "createdAt": 0,
                "endedAt": now - ago * day})
        };
        let mut unread = ended("unread", 9);
        unread["report"] =
            json!({"task": "unread", "title": "unread", "outcome": {"Ok": "It builds."}, "hops": 0, "at": 1});
        let tasks = json!([ended("old", 8), unread, ended("new", 1)]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");

        pick_up(&hub, "b1", &HashSet::new()).expect("picked up");
        let ids = |tasks: Vec<Task>| tasks.into_iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(tasks::load(&hub.store, "b1")), ["unread", "new"], "its report is read first");
        assert_eq!(ids(archive::recent(&hub.store, "b1", 0, 10)), ["old"]);
    }

    /// A plan thread whose task ended left its `request_decision` card open: no actor of it starts with the next host
    /// to take a press, so the card expires instead of refusing every press.
    #[test]
    fn at_host_start_a_card_of_a_thread_whose_task_ended_expires() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), plan: true, ..cfg };
        hub.store.save_bot(&thread).expect("saved");
        let tasks = json!([{"id": "a", "title": "a", "brief": "x", "status": "done", "order": 0, "createdAt": 0,
            "endedAt": now_ms(), "thread": "thread-1"}]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        let card = json!({"decision": true, "text": "Pick?", "choices": ["A", "B"], "status": "pending",
            "asker": "tool"});
        let lane = crate::store::Lane { chat: "thread-1".into() };
        let card = hub.add_entry(&lane, crate::store::EntryKind::Notice, 1, &card).expect("card");

        pick_up(&hub, "b1", &HashSet::new()).expect("picked up");
        assert_eq!(hub.store.entry(&card.id).expect("card").data["status"], "expired");
    }

    /// A thread's Codync worktree counts as the project the host made it of for folder trust (`agent::folder_trust`),
    /// whatever the bot's default project is now; a thread in a folder of its own counts as that folder.
    #[test]
    fn a_threads_worktree_counts_as_the_project_it_was_made_of() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { projects: vec!["/code/other".into()], ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let worktree = crate::service::data_dir().join("worktrees/b1/a").to_string_lossy().into_owned();
        let thread =
            BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), cwd: worktree.clone(), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        let made = |source: Option<&str>| {
            json!([{"id": "a", "title": "a", "brief": "x", "status": "working", "order": 0, "createdAt": 0,
                "thread": "thread-1", "worktree": {"branch": "codync/a", "path": worktree, "cwd": worktree,
                "base": "abc", "source": source}}])
        };
        // Made of the default project of then; the bot's default is another project now.
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &made(Some("/code/app")).to_string()).expect("saved");
        assert_eq!(worktree_project(&hub.store, &thread).as_deref(), Some("/code/app"));
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &made(None).to_string()).expect("saved");
        assert_eq!(worktree_project(&hub.store, &thread), None, "no source saved: it counts as itself");
        let in_project = BotConfig { cwd: "/code/app".into(), ..thread };
        assert_eq!(worktree_project(&hub.store, &in_project), None, "not a Codync worktree");
        assert_eq!(worktree_project(&hub.store, &cfg), None, "not a thread");
    }

    #[test]
    fn a_threads_approvals_follow_its_bots_when_they_change_and_at_host_start() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = bot("b1", "Mika", "/nowhere");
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

    /// A thread left with another mode than its bot's is put right once at host start, and the next start finds
    /// nothing to put right: before 2.65.0 its turn stored a stand-in mode again, so every start counted it
    /// (`approvals_sync_failed` `stale`; the thread's turn is `fallback_e2e::a_threads_stand_in_mode_is_not_stored_on_it`).
    #[test]
    fn a_thread_put_right_at_one_host_start_is_not_put_right_again_at_the_next() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { mode: Some("bypassPermissions".into()), ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig {
            id: "thread-1".into(),
            thread_of: Some("b1".into()),
            mode: Some("agent-full-access".into()),
            ..cfg.clone()
        };
        hub.store.save_bot(&thread).expect("saved");

        align_threads(&hub);
        align_threads(&hub);

        let stale = hub.analytics.take_events().into_iter().filter(|e| e["event"] == "approvals_sync_failed").count();
        assert_eq!(stale, 1, "put right once");
        let row = hub.store.bot("thread-1").expect("read").expect("a thread").config;
        assert_eq!(row.mode.as_deref(), Some("bypassPermissions"));
    }

    /// A thread left with fallbacks of its bot's old login (a host before 2.65.0 saved the bot alone) is put right and
    /// reported once at host start, its head kept.
    #[test]
    fn a_thread_left_on_its_bots_old_fallbacks_is_put_right_once_at_host_start() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { login_profile: Some("new".into()), ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let old = crate::store::Fallback {
            backend: cfg.backend.clone(),
            login_profile: Some("old".into()),
            ..Default::default()
        };
        let thread = BotConfig {
            id: "thread-1".into(),
            thread_of: Some("b1".into()),
            backend: "codex".into(),
            model: Some("o4".into()),
            login_profile: None,
            fallbacks: vec![old],
            ..cfg
        };
        hub.store.save_bot(&thread).expect("saved");

        align_threads(&hub);
        align_threads(&hub);

        let row = hub.store.bot("thread-1").expect("read").expect("a thread").config;
        let logins: Vec<_> = row.fallbacks.iter().map(|f| f.login_profile.as_deref()).collect();
        assert_eq!(logins, [Some("new")]);
        assert_eq!((row.backend.as_str(), row.model.as_deref()), ("codex", Some("o4")), "its head stays");
        let stale = hub.analytics.take_events().into_iter().filter(|e| e["event"] == "thread_fallbacks_stale").count();
        assert_eq!(stale, 1, "put right once");
    }

    /// A thread whose main session was on a fallback its chain no longer has goes back to its head through a handoff:
    /// the old agent's session isn't reopened on the head's agent, and the next message carries the conversation.
    #[test]
    fn a_thread_on_a_fallback_its_chain_lost_hands_off_to_its_head_at_host_start() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { login_profile: Some("new".into()), ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let old = crate::store::Fallback {
            backend: cfg.backend.clone(),
            login_profile: Some("old".into()),
            ..Default::default()
        };
        let thread = BotConfig {
            id: "thread-1".into(),
            thread_of: Some("b1".into()),
            backend: "codex".into(),
            login_profile: None,
            fallbacks: vec![old],
            ..cfg
        };
        hub.store.save_bot(&thread).expect("saved");
        let on = crate::agent::fallback::key(&thread, 1);
        hub.store.kv_set("fallback.on.thread-1", &on).expect("on its old login");
        hub.store.set_session("thread-1", Some("old-login-session")).expect("its session");

        align_threads(&hub);

        let row = hub.store.bot("thread-1").expect("read").expect("a thread");
        assert!(hub.store.kv_get("fallback.on.thread-1").is_none(), "back on its head");
        assert_eq!(row.session_id, None, "Codex doesn't reopen the old login's session");
        assert!(hub.store.kv_get("fallback.handoff.thread-1").is_some(), "its next message carries the conversation");
    }

    /// A group chat follows its member as `group::chats::sync` gives it, not Thread settings: at host start it kept
    /// being set to the threads' mode, which its next room turn set back (`approvals_sync_failed` `stale` each start).
    #[test]
    fn a_group_chat_keeps_its_members_mode_at_host_start_not_thread_settings() {
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::store::Fallback;
        let hub = hub();
        let member = BotConfig {
            mode: Some("bypassPermissions".into()),
            thread_agent: Some(Fallback { backend: "claude".into(), ..Fallback::default() }),
            thread_mode: Some("plan".into()),
            ..bot("b1", "Mika", "/nowhere")
        };
        hub.store.save_bot(&member).expect("saved");
        let id = chats::id("g1", "b1");
        let chat = as_side(&member, member.clone(), id.clone(), 5);
        hub.store.save_bot(&chat).expect("saved");

        align_threads(&hub);
        let row = hub.store.bot(&id).expect("read").expect("the group chat").config;
        assert_eq!(row.mode.as_deref(), Some("bypassPermissions"));
        assert_eq!(serde_json::to_value(&row).ok(), serde_json::to_value(&chat).ok(), "left as it was");
    }

    #[test]
    fn a_threads_memory_switches_follow_its_bots() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { harness_memory: true, ..bot("b1", "Mika", "/nowhere") };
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
    fn a_threads_agent_messaging_follows_its_bots() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        let allowed = BotConfig { agent_messaging: true, harness_mcp: false, ..cfg };
        hub.store.save_bot(&allowed).expect("saved");
        bot_changed(&hub, &allowed);
        let row = hub.store.bot("thread-1").expect("read").expect("a thread").config;
        // One switch for every session of the bot's, so they keep one tool list and share Claude's prompt cache.
        assert!(row.agent_messaging);
        assert!(!row.harness_mcp);
    }

    /// A thread whose row missed its bot's browser switch (a save that failed) takes it at the next host start.
    #[test]
    fn a_thread_that_missed_its_bots_browser_switch_takes_it_at_host_start() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { browser: true, ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), browser: false, ..cfg };
        hub.store.save_bot(&thread).expect("saved");
        align_threads(&hub);
        assert!(hub.store.bot("thread-1").expect("read").expect("a thread").config.browser);
    }

    #[test]
    fn a_threads_compaction_follows_its_bots() {
        use crate::chat::calls::context::tests::{bot, hub};
        use codync_mem::compaction::Threshold;
        let hub = hub();
        let cfg = BotConfig { compaction: Threshold::Tokens(300_000), ..bot("b1", "Mika", "/nowhere") };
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

    #[test]
    fn a_threads_idle_compaction_and_cache_warming_follow_its_bots() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        let cfg = BotConfig { cache_warming: true, idle_compaction: true, ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&cfg).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..cfg.clone() };
        hub.store.save_bot(&thread).expect("saved");
        let switches = || {
            let c = hub.store.bot("thread-1").expect("read").expect("a thread").config;
            (c.idle_choice(), c.cache_warming)
        };

        let off = BotConfig { cache_warming: false, idle_compaction: false, ..cfg.clone() };
        hub.store.save_bot(&off).expect("saved");
        bot_changed(&hub, &off);
        assert_eq!(switches(), ((false, None, None), false));

        let own = BotConfig { idle_compaction_after: Some(120), idle_compaction_size: Some(150_000), ..cfg.clone() };
        hub.store.save_bot(&own).expect("saved");
        align_threads(&hub);
        assert_eq!(switches(), ((true, Some(120), Some(150_000)), true), "at host start too");
    }

    fn working(id: &str, thread: &str) -> Task {
        serde_json::from_value(json!({
            "id": id, "title": id, "brief": "x", "status": "working", "order": 5, "thread": thread, "createdAt": 0,
            "startedAt": 1, "hops": 2,
        }))
        .expect("a task")
    }

    #[test]
    fn a_direct_follow_up_cut_off_on_restart_preserves_only_the_earlier_report() {
        let hub = crate::chat::calls::context::tests::hub();
        hub.ceilings.hold("t1", Hold::message(codync_network::Access::Ask));
        hub.work.answering("t1", 5);
        let mut task = working("a", "t1");
        end(std::slice::from_mut(&mut task), "t1", Outcome::Done(Some("original".into()))).expect("ended");
        task.status = Status::Working;
        task.restarted = true;
        task.told.push("follow-up".into());
        let mut stored = json!([task]);
        stored[0]["replyTo"] = "thread".into();
        let mut saved: [Task; 1] = serde_json::from_value(stored).expect("reloaded");
        let mut over = end_claimed(&hub, &mut saved, "t1", Outcome::Failed(Failure::Restart, CUT_OFF.into()));
        stamp_report(&hub, "t1", &mut saved, &mut over);
        let (ended, _) = over.expect("cut off");
        assert_eq!(ended.status, Status::Failed);
        assert!(ended.report.is_none());
        assert_eq!(finished_properties(&ended, None)["directReply"], "thread");
        assert_eq!(saved[0].told, Vec::<String>::new());
        let earlier = saved[0].report.as_ref().expect("still pending");
        assert_eq!(earlier.outcome, Ok("original".into()));
        assert_eq!((earlier.level, earlier.hops), (None, 2), "what the user asked for since is no part of it");
        // Tried again from its brief, it is no follow-up: ending in its thread is counted apart.
        let again = Task { restarted: false, ..ended };
        assert_eq!(finished_properties(&again, None)["directReply"], "tried_again");
    }

    /// The chat's turn that reads a report goes on from as far into its chain as the thread's work came, a bot's answer
    /// on the way included, and is held as its last turn was. It never counts as the user's own.
    #[tokio::test]
    async fn a_report_goes_on_in_its_threads_chain() {
        use crate::chat::calls::context::tests::{bot, hub};
        use codync_network::Access;
        for (came, hops) in [(None, 2), (Some(5), 5), (Some(0), 1)] {
            let hub = hub();
            hub.rounds.hold();
            hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
            let thread = BotConfig { thread_of: Some("b1".into()), ..bot("t1", "Mika", "/nowhere") };
            hub.store.save_bot(&thread).expect("saved");
            let tasks = json!([working("a", "t1")]).to_string();
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks).expect("saved");
            if let Some(came) = came {
                hub.work.answering("t1", came);
            }
            hub.ceilings.hold("t1", Hold::message(Access::Ask));
            finished(&hub, &thread, Outcome::Done(Some("All green.".into())));
            let report = report_of(&hub.store, "b1", "a").expect("nobody read it yet");
            assert_eq!((report.hops, report.access()), (hops, Access::Ask), "came to {came:?}");
        }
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
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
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
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        hub.set_runtime("b1", |rt| rt.status = crate::hub::BotStatus::Working);
        let late = Settling { at: now_ms() - phase::SETTLE_DEADLINE_MS, why: SettleWhy::BackgroundEnded };
        let task = Task { settling: Some(late), ..working("i1", "thread-1") };
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &json!([task]).to_string()).expect("saved");
        hub.set_runtime("thread-1", |rt| rt.status = crate::hub::BotStatus::Working);
        overdue(&hub, "b1", "thread-1");
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Working, "its turn is writing the report");
        hub.set_runtime("thread-1", |rt| rt.status = crate::hub::BotStatus::NeedsYou);
        overdue(&hub, "b1", "thread-1");
        assert_eq!(tasks::load(&hub.store, "b1")[0].status, Status::Working, "it waits on the user");
        hub.set_runtime("thread-1", |rt| rt.status = crate::hub::BotStatus::Idle);
        overdue(&hub, "b1", "thread-1");
        let failed = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((failed.status, failed.failure), (Status::Failed, Some(Failure::NoReport)));
    }

    /// After a host restart a thread asked for its report is asked again, its deadline from then.
    #[tokio::test]
    async fn a_thread_asked_for_its_report_is_asked_again_after_a_restart() {
        use crate::chat::calls::context::tests::{bot, hub};
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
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
    fn a_routine_run_is_never_done_twice_and_a_silent_run_is_no_failure() {
        let routine = Source::Routine { id: "r".into(), run: "run".into() };
        let mut tasks = [
            Task { source: routine.clone(), ..working("a", "t1") },
            Task { source: routine.clone(), ..working("b", "t2") },
            Task { source: routine.clone(), ..working("c", "t3") },
            // Reopened by a message after its result was posted.
            Task { source: routine, restarted: true, ..working("d", "t4") },
        ];
        for thread in ["t1", "t2"] {
            let cut = end(&mut tasks, thread, Outcome::Failed(Failure::Lost, "lost".into())).expect("it ends at once");
            assert_eq!((cut.status, cut.failure), (Status::Failed, Some(Failure::Lost)), "{thread}");
        }
        let silent = end(&mut tasks, "t3", Outcome::Done(None)).expect("ended");
        assert_eq!((silent.status, silent.failure, silent.result), (Status::Done, None, None));
        assert_eq!(silent.report.expect("the run's end still goes to its routine").outcome, Ok(String::new()));
        // Reopened, it owes a report as the bot's own work does: saying nothing isn't a silent run any more.
        let reopened = end(&mut tasks, "t4", Outcome::Done(None)).expect("ended");
        assert_ne!(reopened.report.expect("a report for the bot's chat").outcome, Ok(String::new()));
        assert_eq!(json!(Failure::TimedOut), "timed_out");
    }

    #[test]
    fn a_reopened_done_task_that_cannot_start_stays_done_and_reports_the_missing_folder() {
        let hub = crate::chat::calls::context::tests::hub();
        let owner = crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere");
        let mut thread = BotConfig {
            thread_of: Some("b1".into()),
            ..crate::chat::calls::context::tests::bot("t1", "Mika", "/gone/worktree")
        };
        hub.store.save_bot(&owner).expect("owner saved");
        hub.store.save_bot(&thread).expect("thread saved");
        let mut tasks = [Task {
            status: Status::Done,
            ended_at: Some(42),
            result: Some("Shipped PR #1.".into()),
            ..working("Ship", "t1")
        }];
        thread::reopen(&hub, &owner, &mut tasks[0], &mut thread).expect("reopened");
        assert!(tasks[0].prior_done.is_some());

        let err = crate::agent::bot::StartFailure::error(
            crate::agent::bot::StartKind::MissingFolder,
            "folder /gone/worktree does not exist",
        );
        let ended = end(&mut tasks, "t1", Outcome::start_failed(&err)).expect("ended");
        assert_eq!(ended.status, Status::Done, "stays done when resume never started");
        assert_eq!(ended.result.as_deref(), Some("Shipped PR #1."));
        assert_eq!(ended.ended_at, Some(42));
        assert_eq!(ended.failure, None);
        assert_eq!(ended.resume_failed.as_ref().map(|f| f.reason), Some("missing_folder"));
        let report = ended.report.expect("failed attempt is still reported on its own");
        assert!(report.stayed_done);
        let words = report_words(&report);
        assert!(words.contains("/gone/worktree") && words.contains("still done with its result"), "{words}");
        let prompt = report_prompt(&[report]);
        assert!(prompt.contains("/gone/worktree") && prompt.contains("still done with its result"), "{prompt}");
    }

    #[test]
    fn a_reopened_task_stopped_before_it_started_does_not_read_done_later() {
        let hub = crate::chat::calls::context::tests::hub();
        let owner = crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere");
        let mut thread = BotConfig {
            thread_of: Some("b1".into()),
            ..crate::chat::calls::context::tests::bot("t1", "Mika", "/nowhere")
        };
        let mut tasks = [Task { status: Status::Done, ended_at: Some(42), ..working("Ship", "t1") }];
        thread::reopen(&hub, &owner, &mut tasks[0], &mut thread).expect("reopened");
        // The user stops it while its agent still starts (`steer::stop_by`), then writes again.
        tasks[0].status = Status::Stopped;
        thread::reopen(&hub, &owner, &mut tasks[0], &mut thread).expect("reopened again");
        let failed = Outcome::Failed(Failure::Start, "no agent".into());
        assert_eq!(end(&mut tasks, "t1", failed).expect("ended").status, Status::Failed);
    }

    #[test]
    fn a_reopened_done_task_that_starts_and_then_fails_is_failed() {
        let hub = crate::chat::calls::context::tests::hub();
        let owner = crate::chat::calls::context::tests::bot("b1", "Mika", "/nowhere");
        let mut thread = BotConfig {
            thread_of: Some("b1".into()),
            ..crate::chat::calls::context::tests::bot("t1", "Mika", "/nowhere")
        };
        hub.store.save_bot(&owner).expect("owner saved");
        hub.store.save_bot(&thread).expect("thread saved");
        let mut tasks = [Task {
            status: Status::Done,
            ended_at: Some(42),
            result: Some("Shipped PR #1.".into()),
            ..working("Ship", "t1")
        }];
        thread::reopen(&hub, &owner, &mut tasks[0], &mut thread).expect("reopened");
        hub.store.kv_set(&tasks::key("b1"), &serde_json::to_string(&tasks).expect("json")).expect("saved");

        round_started(&hub, &thread);
        let mut tasks = tasks::load(&hub.store, "b1");
        assert!(tasks[0].prior_done.is_none(), "prompt began: a failure from here fails the task");
        let ended = end(&mut tasks, "t1", Outcome::Failed(Failure::Agent, "agent crashed".into())).expect("ended");
        assert_eq!(ended.status, Status::Failed);
        assert_eq!(ended.result.as_deref(), Some("agent crashed"));
        assert!(!ended.report.expect("report").stayed_done);
    }
}
