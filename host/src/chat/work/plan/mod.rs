//! Plan threads ([plan threads](../../../../../docs/features/plan-threads.md)): a thread where the bot plans work with
//! the user before anyone does it. It reads and never changes anything, keeps its plan in the host ([`tools`]'s
//! `save_plan`, the `plans` table), and becomes work only when the user says yes ([`start`]).
//!
//! A plan is a task of the bot's box with `kind: plan`, a thread the user's own (`Source::User`: no seat, its result
//! stays in the thread, it notifies as the user's thread). Its thread bot carries `BotConfig::plan`, which every
//! check on the agent's side reads: its `chat` tools (`mcp::ChatOf::Plan`) and its OS sandbox (`crate::sandbox`), the
//! one thing that holds it read only. Plan mode is offered only where that sandbox holds the bot's agent in its folder
//! ([`unavailable`]); a folder in a temporary folder, which the sandbox leaves writable, plans on a [`copy`].

pub mod copy;
mod prompts;
pub mod start;
pub mod tools;

pub(super) use copy::stash_commit;

use super::tasks::{self, Kind, Setup, Source, Status, Task};
use super::worktree::PlaceChoice;
use super::{MAX_BRIEF, MAX_TITLE, dispatch};
use crate::agent::bot::NoticeStyle;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::sandbox::Unavailable;
use crate::store::{BotConfig, Entry, EntryKind, Lane, Store};
use anyhow::{Context as _, Result, anyhow, ensure};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::sync::Arc;

pub use prompts::PLAN as PROMPT;

/// Plan threads of one bot that work at once at most: a further one the user opens waits, and the bot's
/// `open_plan` past it is refused.
pub const PLAN_LIMIT: usize = 3;
/// The longest plan, in bytes.
pub const MAX_PLAN: usize = 64 * 1024;

/// How a plan thread was opened (`plan_opened`'s `via`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// `/plan <topic>` in the bot's chat (typed, or filled in from the + menu or the slash list).
    Command,
    /// The bot's `open_plan`, once the user said yes on its card.
    Bot,
}

/// Why a plan thread wasn't opened (`plan_open_refused`'s `reason`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Refused {
    Group,
    /// A thread, or the computer's threads without a bot: a plan needs a bot's tools.
    NotABot,
    Limit,
    Ceiling,
    NotLead,
    Invalid,
    /// The throwaway copy of its folder couldn't be made.
    Copy,
    /// The sandbox can't hold its agent in its folder on this computer (`plan_unavailable` says why).
    Unavailable,
}

/// Counts `plan_open_refused` and answers the error that says why.
fn refuse(hub: &Hub, reason: Refused, why: &str) -> anyhow::Error {
    let properties = json!({"reason": reason});
    analytics::capture(hub, Event::PlanOpenRefused, properties.as_object().cloned().unwrap_or_default());
    anyhow!("{why}")
}

/// The topic of a `/plan` message, or `None` when the text isn't one. `Some("")` is `/plan` alone.
pub fn parse(text: &str) -> Option<&str> {
    command(text, "/plan")
}

/// Whether `text` is `/start` (a plan thread's command: start work from the latest saved plan now).
pub fn parse_start(text: &str) -> bool {
    command(text, "/start").is_some_and(str::is_empty)
}

/// What follows the command `name` at the start of `text` (`/planner` is another command).
fn command<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let rest = text.trim_start().strip_prefix(name)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// What a new plan thread is opened with.
pub struct Opening {
    pub title: String,
    /// Its first message: the user's topic, or the bot's brief.
    pub brief: String,
    /// The chat's last messages, for one opened from the chat.
    pub context: Option<String>,
    /// What it runs with in place of the bot's setup (the folder the bot's `open_plan` names).
    pub setup: Setup,
    pub via: Via,
}

/// Opens a plan thread with `bot` and answers its task's id. Blocking: a copy may be made for its agent.
pub fn open(hub: &Arc<Hub>, bot: &str, opening: Opening) -> Result<String> {
    let cfg = hub.store.bot(bot)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    if cfg.is_group() {
        return Err(refuse(hub, Refused::Group, "Plan threads open in a bot's own chat, not in a group."));
    }
    if cfg.is_thread() || cfg.plain {
        return Err(refuse(hub, Refused::NotABot, "Plan threads need a bot: pick one to plan with."));
    }
    if opening.via == Via::Bot && hub.ceilings.holds(&cfg.id) {
        return Err(refuse(hub, Refused::Ceiling, "A plan thread can't be opened in this turn."));
    }
    let brief = opening.brief.trim();
    if brief.is_empty() || brief.len() > MAX_BRIEF {
        return Err(refuse(
            hub,
            Refused::Invalid,
            &format!("A plan starts with a topic of at most {MAX_BRIEF} bytes."),
        ));
    }
    let checked = (|| {
        let full = |cwd: &str| Path::new(cwd).is_absolute();
        ensure!(opening.setup.cwd.as_deref().is_none_or(full), "a thread's folder is a full path");
        let run = opening.setup.over(&crate::agent::fallback::threads(&cfg));
        crate::hub::validate(&run)?;
        Ok(run)
    })();
    let run = checked.map_err(|error| refuse(hub, Refused::Invalid, &format!("{error:#}")))?;
    let agent = run.backend.clone();
    let title: String = opening
        .title
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Plan")
        .chars()
        .take(MAX_TITLE)
        .collect();
    let snapshot = opening.context.as_deref().map_or(0, |c| c.lines().count());
    let mut task = Task {
        kind: Kind::Plan,
        source: Source::User,
        setup: Setup { place: Some(PlaceChoice::Here), ..opening.setup },
        context: opening.context.filter(|c| !c.trim().is_empty()),
        ..Task::waiting(&title, brief, None, None, 0)
    };
    let folder = task.existing_folder(&cfg)?;
    if let Err(error) = available(hub, &agent, run.login_profile.as_deref(), Path::new(&folder), At::Open) {
        return Err(refuse(hub, Refused::Unavailable, &error.to_string()));
    }
    if crate::sandbox::in_temp(Path::new(&folder)) {
        let copied = copy::make(&folder, &task.id)
            .with_context(|| format!("copying {folder} for the plan thread"))
            .map_err(|error| refuse(hub, Refused::Copy, &format!("{error:#}")))?;
        task.copy_of = Some(folder);
        task.setup.cwd = Some(copied);
    }
    let id = task.id.clone();
    let mut over_limit = false;
    let put = tasks::change(hub, bot, |tasks| {
        over_limit = opening.via == Via::Bot && live_plans(tasks) >= PLAN_LIMIT;
        if !over_limit {
            task.order = tasks::last(tasks);
            tasks.push(task.clone());
        }
        Ok(())
    });
    if put.is_err() || over_limit {
        if let Some(cwd) = task.copy_of.as_ref().and(task.setup.cwd.as_deref()) {
            copy::remove(cwd);
        }
        put?;
        return Err(refuse(hub, Refused::Limit, &limit_message()));
    }
    let properties = json!({"via": opening.via, "agent": agent, "hold": "sandbox", "snapshot": snapshot});
    analytics::capture(hub, Event::PlanOpened, properties.as_object().cloned().unwrap_or_default());
    let added = json!({"outcome": "added", "after": false, "source": Source::User.kind(), "kind": Kind::Plan.as_str()});
    analytics::capture(hub, Event::WorkAdded, added.as_object().cloned().unwrap_or_default());
    dispatch(hub, bot);
    Ok(id)
}

/// Why the bot's plan thread doesn't open past [`PLAN_LIMIT`].
pub(super) fn limit_message() -> String {
    format!("{PLAN_LIMIT} plan threads already work: wait for one to end, or ask the user to open it")
}

/// How many of `tasks` are plans whose thread works now.
fn live_plans(tasks: &[Task]) -> usize {
    tasks.iter().filter(|t| t.kind == Kind::Plan && t.status.live()).count()
}

/// Whether waiting plan `task` waits for a plan thread of its bot to end ([`PLAN_LIMIT`]).
pub(super) fn held(tasks: &[Task], task: &Task) -> bool {
    task.kind == Kind::Plan && live_plans(tasks) >= PLAN_LIMIT
}

/// `/plan <topic>`, saved in `cfg`'s chat as `e`: opens the plan thread with the chat's last messages, and a notice
/// under the message opens it. Off the async workers: its agent may need a copy of the folder.
pub fn handle_command(hub: &Arc<Hub>, cfg: &BotConfig, e: &Entry) {
    let topic = e.data["text"].as_str().and_then(parse).unwrap_or_default().to_owned();
    let quote = e.data["replyTo"]["text"].as_str().map(str::to_owned);
    let (hub, cfg) = (hub.clone(), cfg.clone());
    tokio::task::spawn_blocking(move || {
        if topic.is_empty() {
            // A bare `/plan` where plan mode can't run says why, not what to write after it.
            match unavailable_in_chat(&hub.store, &cfg) {
                Some(u) => {
                    // Counted under the agent the plan thread would run on (the bot's thread agent, if set).
                    let agent = new_plan(&cfg, None).0.backend;
                    opened(&hub, &cfg, Err(unavailable_error(&hub, &agent, &u, At::Open)));
                }
                None => notice(&hub, &cfg, "Write what to plan after `/plan`.", NoticeStyle::Info, None),
            }
            return;
        }
        let context = crate::chat::side::snapshot(&hub.store, &cfg.id).ok().map(|snapshot| match quote {
            Some(quote) => format!("{snapshot}\n\nThe plan replies to this message:\n{}", quote.trim()),
            None => snapshot,
        });
        let opening =
            Opening { title: topic.clone(), brief: topic, context, setup: Setup::default(), via: Via::Command };
        opened(&hub, &cfg, open(&hub, &cfg.id, opening));
    });
}

/// Says in `cfg`'s chat how opening a plan thread went: a notice that opens it, or why it didn't open.
pub fn opened(hub: &Hub, cfg: &BotConfig, opened: Result<String>) {
    match opened {
        Ok(task) => {
            let title = plan_task(&hub.store, &cfg.id, &task).map(|t| t.title).unwrap_or_default();
            let link = json!({"id": task, "title": title});
            notice(hub, cfg, &format!("Planning · {title}"), NoticeStyle::Info, Some(link));
        }
        Err(error) => {
            tracing::info!(bot = %cfg.id, error = format!("{error:#}"), "plan thread not opened");
            notice(hub, cfg, &format!("The plan thread didn't open: {error:#}"), NoticeStyle::Error, None);
        }
    }
}

/// A notice in `cfg`'s chat, in the turn it is on; `plan`: the plan thread it opens (`data.planThread`).
pub(super) fn notice(hub: &Hub, cfg: &BotConfig, text: &str, style: NoticeStyle, plan: Option<Value>) {
    let mut data = json!({"text": text, "style": style});
    if let Some(plan) = plan {
        data["planThread"] = plan;
    }
    hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.live_turn(&cfg.id), &data);
}

/// The row a save leaves in the plan thread `cfg`, which opens that version (`data.planDoc`).
fn saved_notice(hub: &Hub, cfg: &BotConfig, version: i64, title: &str) {
    let data =
        json!({"text": format!("Plan saved · v{version} · {title}"), "planDoc": {"version": version, "title": title}});
    hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.live_turn(&cfg.id), &data);
}

/// A new plan thread for `task` (from `dispatch`): its config says it plans, and its fallbacks are only agents the
/// sandbox holds where it works.
pub(super) fn prepare_thread(store: &Store, thread: &mut BotConfig, task: &Task) {
    if task.kind != Kind::Plan {
        return;
    }
    thread.plan = true;
    hold_fallbacks(store, thread);
}

/// Keeps on plan thread `thread`'s chain only the agents the sandbox holds where it works, each time the chain is
/// built again (a new thread, a model picked, the bot's chain changed): a turn moving down the chain then never lands on
/// one plan mode refuses. Other threads are left as they are.
pub fn hold_fallbacks(store: &Store, thread: &mut BotConfig) {
    if !thread.plan {
        return;
    }
    let cwd = thread.cwd.clone();
    thread.fallbacks.retain(|f| {
        let start = crate::sandbox::Start::InPlace;
        crate::sandbox::unavailable_in(store, &f.backend, f.login_profile.as_deref(), Path::new(&cwd), start).is_none()
    });
}

/// Why plan mode isn't offered in bot `cfg`'s chat, if it isn't: its agent in the folder a `/plan` opens in (its
/// default project, else its own folder). Clients show it on their Plan item (`planUnavailable` on the bot).
pub fn unavailable_in_chat(store: &Store, cfg: &BotConfig) -> Option<Unavailable> {
    if cfg.is_group() || cfg.is_thread() || cfg.plain {
        return None;
    }
    let (run, folder) = new_plan(cfg, None);
    let start = crate::sandbox::Start::NewPlan;
    crate::sandbox::unavailable_in(store, &run.backend, run.login_profile.as_deref(), Path::new(&folder), start)
}

/// The agent a new plan thread of bot `cfg` runs on, and its folder: `folder`, else the bot's default project, else its
/// own folder.
pub(super) fn new_plan(cfg: &BotConfig, folder: Option<&str>) -> (BotConfig, String) {
    let run = Setup::default().over(&crate::agent::fallback::threads(cfg));
    let setup = Setup { cwd: folder.map(str::to_owned), ..Setup::default() };
    let folder = Task { source: Source::User, setup, ..Task::waiting("", "", None, None, 0) }.folder(cfg);
    (run, folder)
}

/// Refuses plan mode for agent `agent` on `login_profile` in `folder` where the sandbox can't hold it there, counted
/// (`plan_unavailable`, at `at`), with the words the user reads.
pub fn available(hub: &Hub, agent: &str, login_profile: Option<&str>, folder: &Path, at: At) -> Result<()> {
    // Only opening one makes the copy of a folder in a temporary folder; a turn or a switch runs where it is.
    let start = if at == At::Open { crate::sandbox::Start::NewPlan } else { crate::sandbox::Start::InPlace };
    match crate::sandbox::unavailable_in(&hub.store, agent, login_profile, folder, start) {
        Some(unavailable) => Err(unavailable_error(hub, agent, &unavailable, at)),
        None => Ok(()),
    }
}

/// Counts `plan_unavailable` (why, never the folder; which agent; where) and gives the user's words as the error.
pub fn unavailable_error(hub: &Hub, agent: &str, unavailable: &Unavailable, at: At) -> anyhow::Error {
    let properties = json!({"reason": unavailable.why, "agent": agent, "at": at});
    analytics::capture(hub, Event::PlanUnavailable, properties.as_object().cloned().unwrap_or_default());
    anyhow!("{}", unavailable_message(unavailable))
}

/// Where plan mode was found unavailable (`plan_unavailable`'s `at`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum At {
    /// Opening a plan thread.
    Open,
    /// A turn of a plan thread opened before (another computer's sandbox, an update, an agent switched to).
    Turn,
    /// Switching a plan thread's agent.
    Switch,
}

/// What the user reads when plan mode isn't available.
pub fn unavailable_message(unavailable: &Unavailable) -> String {
    format!("Plan mode isn't available here: {}.", unavailable.text)
}

/// What plan thread `cfg` is told in its instructions, beside a thread's own: how it plans, a copy's folder, and the
/// chat's messages it opened with.
pub fn instructions(store: &Store, cfg: &BotConfig) -> Option<String> {
    let task = task_of(store, cfg)?;
    let mut lines = vec![PROMPT.to_owned()];
    if let Some(original) = &task.copy_of {
        lines.push(prompts::copy_line(original));
    }
    if let Some(context) = &task.context {
        lines.push(prompts::context_block(context));
    }
    Some(lines.join("\n\n"))
}

/// What a plan's or a working task's row adds on the wire: `kind`, the latest plan (`planDoc`), the links between
/// them (`started`, `fromPlan`), what holds its agent (`hold`: always `sandbox`, still sent for older clients) and, on
/// a copy, the user's folder it plans for. `status` is the one the row shows: an open plan that needs the user is
/// listed once, as needing them, not also as open.
pub(super) fn row_fields(store: &Store, task: &Task, status: Status) -> Map<String, Value> {
    let mut row = Map::new();
    if let Some(from) = &task.from_plan {
        row.insert("fromPlan".into(), json!({"task": from.task, "version": from.version}));
    }
    if task.kind != Kind::Plan {
        return row;
    }
    row.insert("kind".into(), "plan".into());
    if !task.started.is_empty() {
        row.insert("started".into(), json!(task.started));
    }
    // Only the OS sandbox holds a plan now; older clients still read `hold` to say so.
    row.insert("hold".into(), "sandbox".into());
    if let Some(original) = &task.copy_of {
        row.insert("folder".into(), original.clone().into());
    }
    if let Some(thread) = task.thread.as_deref()
        && let Ok(Some(plan)) = store.plan(thread, None)
    {
        row.insert("planDoc".into(), json!({"version": plan.version, "title": plan.title, "savedAt": plan.saved_at}));
    }
    if open_start_card(store, task).is_some() {
        row.insert("startCard".into(), true.into());
    } else if is_open(task) && status != Status::NeedsYou {
        // A plan that waits on the user (its start card, a question's card) reads needsYou: `planOpen` only marks a done one.
        row.insert("planOpen".into(), true.into());
    }
    row
}

/// A message the user writes to plan `task_id` of `bot` (`thread::message`): `/start` starts work from the latest plan
/// without reaching the agent (answered here); anything else ends the open start card (`changes`, or the option it
/// names), then goes to the agent as usual (`None`).
/// `nonce`: the client's, so a `/start` sent twice starts work once.
pub fn on_message(hub: &Arc<Hub>, bot: &str, task_id: &str, text: &str, nonce: &str) -> Result<Option<Value>> {
    let Some(task) = plan_task(&hub.store, bot, task_id) else {
        return Ok(None);
    };
    if parse_start(text) {
        let thread = task.thread.clone().context("the plan thread hasn't started yet")?;
        if let Some(sent) = Some(nonce).filter(|n| !n.is_empty()).and_then(|n| hub.store.find_by_nonce(&thread, n)) {
            return Ok(Some(json!({"entry": sent, "reopened": null, "queued": null})));
        }
        let data = json!({"text": text.trim(), "status": "sent", "planCommand": "start", "clientNonce": nonce});
        let entry = hub
            .add_entry(&Lane::main(&thread), EntryKind::User, hub.store.live_turn(&thread), &data)
            .ok_or_else(|| anyhow!("couldn't save the message"))?;
        start::by_command(hub, bot, &task);
        return Ok(Some(json!({"entry": entry, "reopened": false, "queued": false})));
    }
    if let Some(card) = task.start_card.as_deref() {
        start::typed(hub, bot, task_id, card, text);
    }
    Ok(None)
}

/// The latest plan of plan task `task` of `bot`, or the version asked (`readPlan`): its text with every version listed.
pub fn read(store: &Store, bot: &str, task: &str, version: Option<i64>) -> Result<Value> {
    let task = plan_task(store, bot, task)
        .or_else(|| super::archive::task(store, bot, task).filter(|t| t.kind == Kind::Plan))
        .ok_or_else(|| anyhow!("no such plan"))?;
    let thread = task.thread.context("no plan saved yet")?;
    let plan = store.plan(&thread, version)?.context("no plan saved yet")?;
    let versions = store.plan_versions(&thread)?;
    Ok(
        json!({"version": plan.version, "title": plan.title, "text": plan.text, "savedAt": plan.saved_at, "versions": versions}),
    )
}

/// What a plan's row in the bot's `work_status` adds (`row`): that it is a plan thread, its latest saved version and
/// the work started from it, so the bot can tell it from work and talk to it.
pub(super) fn status_fields(store: &Store, task: &Task, row: &mut Value) {
    if task.kind != Kind::Plan {
        return;
    }
    row["kind"] = "plan".into();
    // Its turn ended but it waits on the user, who hasn't started work from it: open, not done.
    if is_open(task) {
        row["status"] = "open".into();
    }
    if let Some(plan) = task.thread.as_deref().and_then(|thread| store.plan(thread, None).ok().flatten()) {
        row["planVersion"] = plan.version.into();
    }
    if !task.started.is_empty() {
        row["workStarted"] = json!(task.started);
    }
}

/// The bot's open plan threads among `shown` (working, waiting on the user, or open between turns), for its box
/// summary: they take no seat, so they are named apart from its work.
// interface-text-ok: the agent reads it
pub(super) fn summary_line(shown: &[tasks::Shown]) -> Option<String> {
    let open: Vec<String> = shown
        .iter()
        .filter(|s| s.task.kind == Kind::Plan && (!s.status.ended() || is_open(&s.task)))
        .map(|s| format!("\"{}\" ({})", s.task.title, s.task.id))
        .collect();
    (!open.is_empty()).then(|| {
        format!(
            "Plan threads open from the chat (no seat, they never report): {}. send_message to thread:<taskId> reaches them; only the \
             user starts work from a plan.",
            open.join(", ")
        )
    })
}

/// Whether ended plan `task` is still kept for work started from it that `exists` (in its bot's box or archive).
pub(super) fn kept_for_work(task: &Task, exists: impl Fn(&str) -> bool) -> bool {
    task.kind == Kind::Plan && task.started.iter().any(|id| exists(id))
}

/// A plan's copy goes with it (a thread no longer kept: `archive`'s delete).
pub(super) fn forget(tasks: &[Task]) {
    for task in tasks.iter().filter(|t| t.copy_of.is_some()) {
        if let Some(cwd) = &task.setup.cwd {
            copy::remove(cwd);
        }
    }
}

/// Plan task `id` of `bot`, in its box.
pub(super) fn plan_task(store: &Store, bot: &str, id: &str) -> Option<Task> {
    tasks::load(store, bot).into_iter().find(|t| t.id == id && t.kind == Kind::Plan)
}

/// The plan task of plan thread `cfg`, working or not: a plan thread has one task for good.
/// The user's folder plan thread `cfg` works on a throwaway copy of, if it does.
pub fn copied_from(store: &Store, cfg: &BotConfig) -> Option<std::path::PathBuf> {
    // One that's gone (a temporary folder emptied) has nothing left to hide, and a missing path to hide inside a
    // writable folder would stop the sandbox from starting.
    task_of(store, cfg)?.copy_of.map(std::path::PathBuf::from).filter(|original| original.exists())
}

pub(super) fn task_of(store: &Store, cfg: &BotConfig) -> Option<Task> {
    let bot = cfg.thread_of.as_deref()?;
    tasks::load(store, bot).into_iter().find(|t| t.kind == Kind::Plan && t.thread.as_deref() == Some(&cfg.id))
}

/// Whether plan `task` is still open: its agent's turn ended but the user hasn't started work from it, stopped it or
/// seen it fail. It stays in the box and lists with the threads that run (`planOpen` on the wire), never as done.
pub(super) fn is_open(task: &Task) -> bool {
    task.kind == Kind::Plan && task.status == Status::Done && task.started.is_empty()
}

/// Plan `task`'s start card while it waits for the user. The card itself says so: `start_card` still names one that
/// expired without the plan hearing of it (a host restart).
pub(super) fn open_start_card(store: &Store, task: &Task) -> Option<Entry> {
    task.start_card.as_deref().and_then(|card| store.entry(card)).filter(Entry::waits_on_user)
}

/// Whether plan `task`, between turns, waits on the user to answer its start card.
pub(super) fn awaits_start(store: &Store, task: &Task) -> bool {
    task.kind == Kind::Plan && !task.status.live() && open_start_card(store, task).is_some()
}

#[cfg(test)]
mod tests;
