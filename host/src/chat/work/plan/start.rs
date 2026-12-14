//! Turning a plan into work, and the host's own cards for plans: the start card in a plan thread
//! (`propose_start_work`), and the card in the bot's chat that asks before the bot's `open_plan` opens one. Both are
//! answered here, never by a waiting tool call: only the user's press (or `/start`, or the option typed) starts work.
//! The agent can't.

mod typed;

pub(crate) use typed::restore_typed_choices;
pub(in crate::chat::work) use typed::{
    ChoiceAttempt, apply_typed_choice, choice_belongs_to, queue_typed_choice, reject_typed_choice,
};

use super::super::tasks::FromPlan;
use super::{Kind, Opening, Setup, Task, Via, tasks};
use crate::LockExt;
use crate::agent::bot::NoticeStyle;
use crate::analytics::{self, Event};
use crate::chat::decision::{self, Answers};
use crate::chat::messages;
use crate::hub::Hub;
use crate::remote::push::{self, AlertKind, AlertSource};
use crate::store::{BotConfig, Entry, EntryKind, Lane, Plan};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const START: &str = "Start working";
const AS_ONE: &str = "Start as one thread";
pub(crate) const NOT_YET: &str = "Not yet";
const OPEN: &str = "Open plan thread";
const NOT_NOW: &str = "Not now";

/// One of several working threads a plan starts as.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub title: String,
    pub brief: String,
    /// The title of the part it follows, in that part's session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// The part `parts[i]` follows (`after`), by position; a part named after itself follows none.
fn follows(parts: &[Part], i: usize) -> Option<usize> {
    let title = parts[i].after.as_deref()?;
    parts.iter().position(|p| p.title == title).filter(|at| *at != i)
}

/// Whether some parts follow each other round in a loop (A after B, B after A): each would wait on the other forever.
pub(super) fn parts_loop(parts: &[Part]) -> bool {
    (0..parts.len()).any(|start| {
        std::iter::successors(follows(parts, start), |at| follows(parts, *at)).take(parts.len()).any(|at| at == start)
    })
}

/// How a start card ended (`plan_work_answered`'s `outcome`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Started,
    NotYet,
    /// The user wrote something else to the thread.
    Changes,
    /// The plan was saved again: the card named an older version.
    Superseded,
    /// The plan thread was stopped.
    Stopped,
    /// The host restarted while the card waited.
    Restart,
}

/// How work started (`plan_work_started`'s `via`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum StartedBy {
    Card,
    Command,
}

/// The start card for `plan` (its latest version) in plan `task`'s thread, which then needs the user.
pub(super) fn post_card(
    hub: &Arc<Hub>,
    bot: &str,
    task: &Task,
    plan: &Plan,
    note: Option<&str>,
    parts: &[Part],
) -> Result<()> {
    let thread = task.thread.clone().ok_or_else(|| anyhow!("the plan thread hasn't started"))?;
    let owner = hub.store.bot(bot)?.ok_or_else(|| anyhow!("unknown bot"))?.config;
    let folder = work_folder(task, &owner);
    let mut question = format!("Start working on this plan?\n{} · v{}\nIn {folder}", plan.title, plan.version);
    if let Some(note) = note {
        question = format!("{question}\n\n{note}");
    }
    let choices: Vec<String> = if parts.is_empty() {
        vec![START.into(), NOT_YET.into()]
    } else {
        vec![format!("Start {} threads", parts.len()), AS_ONE.into(), NOT_YET.into()]
    };
    let mut data = decision::card(&question, &choices, Some(0), Answers::OptionsOnly);
    data["planStart"] =
        json!({"version": plan.version, "parts": parts, "folder": folder, "starts": task.started.len()});
    let card = hub
        .add_entry(&Lane::main(&thread), EntryKind::Notice, hub.store.live_turn(&thread), &data)
        .ok_or_else(|| anyhow!("couldn't save the card"))?;
    tasks::change(hub, bot, |tasks| {
        tasks::find(tasks, &task.id)?.start_card = Some(card.id.clone());
        Ok(())
    })?;
    let properties = json!({"version": plan.version, "parts": parts.len()});
    analytics::capture(hub, Event::PlanWorkProposed, properties.as_object().cloned().unwrap_or_default());
    // Tapping it opens the plan thread (it is the user's).
    if let Some(row) = hub.store.bot(&thread)? {
        push::notify(
            hub,
            &row.config,
            None,
            &owner.name,
            "Start working on this plan?",
            AlertKind::NeedsInput,
            AlertSource::Card,
            None,
        );
    }
    hub.emit_bot(bot);
    Ok(())
}

/// The card in `cfg`'s chat that asks whether to open the plan thread the bot suggests (`open_plan`).
pub(super) fn ask_open(hub: &Arc<Hub>, cfg: &BotConfig, title: &str, brief: &str, folder: Option<&str>) -> Result<()> {
    let question = format!("Open a plan thread for “{title}”?\n\n{brief}");
    let question: String = question.chars().take(decision::MAX_QUESTION).collect();
    let mut data = decision::card(&question, &[OPEN.into(), NOT_NOW.into()], None, Answers::OptionsOnly);
    data["planOpen"] = json!({"title": title, "brief": brief, "folder": folder});
    hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.live_turn(&cfg.id), &data)
        .ok_or_else(|| anyhow!("couldn't save the card"))?;
    let asks = format!("Open a plan thread for “{title}”?");
    push::notify(
        hub,
        cfg,
        None,
        &cfg.name,
        &codync_agent::acp::truncate(&asks, 120),
        AlertKind::NeedsInput,
        AlertSource::Card,
        None,
    );
    Ok(())
}

/// Whether `card` is one of the host's plan cards, answered by [`answer`] rather than a waiting call.
pub fn is_plan_card(card: &Entry) -> bool {
    !card.data["planStart"].is_null() || !card.data["planOpen"].is_null()
}

/// A press on plan card `card` (`respondDecision`): `option` as one of its choices.
pub fn answer(hub: &Arc<Hub>, card: &Entry, option: &str) -> Result<Value> {
    let choice = decision::pick(&decision::choices(card), option, false)
        .ok_or_else(|| anyhow!("no such option on that card"))?;
    if card.data["planOpen"].is_object() {
        return answer_open(hub, card, &choice);
    }
    let (bot, task) = plan_of_card(hub, card)?;
    answer_start(hub, &bot, &task, card, &choice)
}

/// The bot and plan task whose thread `card` is in.
fn plan_of_card(hub: &Hub, card: &Entry) -> Result<(String, Task)> {
    let thread = hub.store.bot(&card.bot_id)?.ok_or_else(|| anyhow!("the plan thread is gone"))?.config;
    let task = super::task_of(&hub.store, &thread).ok_or_else(|| anyhow!("the plan is gone"))?;
    Ok((thread.owner().to_owned(), task))
}

/// The start card answered with `choice`: work starts from the version it names, or it ends as not yet. The card
/// closes only once the work started: if it can't, it stays open and the error says why.
fn answer_start(hub: &Arc<Hub>, bot: &str, task: &Task, card: &Entry, choice: &str) -> Result<Value> {
    let work = tasks::change(hub, bot, |all| {
        let current = tasks::find(all, &task.id)?;
        start_thread(hub, current, Some(&card.bot_id), StartedBy::Card)?;
        ensure!(current.start_card.as_deref() == Some(&card.id), "that card is no longer open");
        current.start_card = None;
        if choice == NOT_YET {
            return Ok(None);
        }
        let current = current.clone();
        let version = card.data["planStart"]["version"].as_i64();
        let parts: Vec<Part> = if choice == AS_ONE {
            Vec::new()
        } else {
            serde_json::from_value(card.data["planStart"]["parts"].clone()).unwrap_or_default()
        };
        start_work(hub, bot, all, current, version, &parts).map(Some)
    })?;
    let outcome = if let Some(work) = work {
        report_work(hub, &work, StartedBy::Card);
        Answer::Started
    } else {
        Answer::NotYet
    };
    close(hub, bot, &task.id, card, Some(choice));
    captured(hub, outcome);
    Ok(json!({"choice": choice}))
}

/// The bot's open card answered: the plan thread opens on a yes, with the chat's last messages and the bot's brief.
fn answer_open(hub: &Arc<Hub>, card: &Entry, choice: &str) -> Result<Value> {
    let cfg = hub.store.bot(&card.bot_id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    let mut data = card.data.clone();
    decision::mark_answered(&mut data, choice, None);
    hub.set_entry(&card.id, &data);
    if choice != OPEN {
        return Ok(json!({"choice": choice}));
    }
    let open = &card.data["planOpen"];
    let title = open["title"].as_str().unwrap_or("Plan").to_owned();
    let brief = open["brief"].as_str().unwrap_or_default().to_owned();
    let setup = Setup { cwd: open["folder"].as_str().map(str::to_owned), ..Setup::default() };
    let (hub, owned) = (hub.clone(), cfg.clone());
    tokio::task::spawn_blocking(move || {
        let context = crate::chat::side::snapshot(&hub.store, &owned.id).ok();
        let opening = Opening { title, brief, context, setup, via: Via::Bot };
        super::opened(&hub, &owned, super::open(&hub, &owned.id, opening));
    });
    Ok(json!({"choice": choice}))
}

/// The start card `card` of plan `task_id` ends: answered with `choice`, or (none) because something else came.
fn close(hub: &Hub, bot: &str, task_id: &str, card: &Entry, choice: Option<&str>) {
    if let Err(error) = hub.edit_entry(&card.id, |current| {
        if !current.waits_on_user() {
            return Ok(false);
        }
        match choice {
            Some(choice) => decision::mark_answered(&mut current.data, choice, None),
            None => decision::mark_expired(&mut current.data, "the plan moved on"),
        }
        Ok(true)
    }) {
        tracing::warn!(error = format!("{error:#}"), "couldn't close a plan's start card");
    }
    let cleared = tasks::change(hub, bot, |tasks| {
        if let Ok(task) = tasks::find(tasks, task_id)
            && task.start_card.as_deref() == Some(card.id.as_str())
        {
            task.start_card = None;
        }
        Ok(())
    });
    if let Err(error) = cleared {
        tracing::warn!(task = task_id, error = format!("{error:#}"), "couldn't clear a plan's start card");
    }
    hub.emit_bot(bot);
}

/// `plan_work_answered`.
fn captured(hub: &Hub, outcome: Answer) {
    let properties = json!({"outcome": outcome});
    analytics::capture(hub, Event::PlanWorkAnswered, properties.as_object().cloned().unwrap_or_default());
}

/// A start card was waiting when the host restarted: it expired (`Store::expire_pending`).
pub fn expired_by_restart(hub: &Hub) {
    captured(hub, Answer::Restart);
}

/// A new save of plan `task_id` ends its open start card `card`, which named the version before.
pub(super) fn supersede(hub: &Hub, bot: &str, task_id: &str, card: &str) {
    expire(hub, bot, task_id, card, Answer::Superseded);
}

/// Plan `task_id` was stopped: its open start card `card` ends, so no work starts from it.
pub fn stopped(hub: &Hub, bot: &str, task_id: &str, card: &str) {
    expire(hub, bot, task_id, card, Answer::Stopped);
}

/// Plan `task_id`'s start card `card` ends unanswered, if it is still open (`outcome`: why).
fn expire(hub: &Hub, bot: &str, task_id: &str, card: &str, outcome: Answer) {
    if let Some(card) = pending(hub, card) {
        close(hub, bot, task_id, &card, None);
        captured(hub, outcome);
    }
}

fn pending(hub: &Hub, card: &str) -> Option<Entry> {
    hub.store.entry(card).filter(|c| decision::Status::of(&c.data) == Some(decision::Status::Pending))
}

/// Under the box lock, save the reply. Feedback closes the exact card in the same write.
pub(in crate::chat::work) fn save_reply(
    hub: &Hub,
    bot: &str,
    tasks: &mut [Task],
    task_id: &str,
    thread: &BotConfig,
    card: &str,
    mut data: Value,
) -> Result<(Entry, bool, bool)> {
    let task = tasks::find(tasks, task_id)?;
    let save = |data| messages::save_once(hub, thread, data).map(|(entry, added)| (entry, added, false));
    let Some(mut card) =
        hub.store.read_entry(card)?.filter(|c| c.bot_id == thread.id && c.data["planStart"].is_object())
    else {
        return save(data);
    };
    let text = data["text"].as_str().unwrap_or_default();
    if let Some(choice) = decision::pick(&decision::choices(&card), text, true) {
        let owner = hub.store.bot(bot)?.filter(|r| !r.deleted).context("unknown bot")?.config;
        typed::mark_intent(&mut data, &owner, task, &card, &choice)?;
        let (entry, added) = messages::save_once(hub, thread, data)?;
        return Ok((entry, added, true));
    }
    if task.start_card.as_deref() != Some(&card.id) || !card.waits_on_user() {
        return save(data);
    }
    decision::mark_expired(&mut card.data, "the plan moved on");
    task.start_card = None;
    data["status"] = "queued".into();
    data["planFeedback"] = json!({"botId": bot, "taskId": task_id});
    let (entry, added) = hub
        .add_plan_feedback(
            &Lane::main(&thread.id),
            hub.store.max_turn(&thread.id) + 1,
            &data,
            &card,
            (&tasks::key(bot), &serde_json::to_string(tasks)?),
        )
        .context("couldn't save the feedback and close the plan's start card")?;
    if added {
        captured(hub, Answer::Changes);
        hub.emit_bot(bot);
    } else {
        tasks::find(tasks, task_id)?.start_card = Some(card.id);
    }
    Ok((entry, added, false))
}

/// `/start` uses the current plan, or lets the normal send path recover a saved reply with the same nonce.
pub(super) fn by_command(
    hub: &Arc<Hub>,
    bot: &str,
    task_id: &str,
    expected: Option<&str>,
    text: &str,
    nonce: &str,
) -> Result<Option<Value>> {
    let guard = hub.work.boxes.locked();
    let task = super::plan_task(&hub.store, bot, task_id).context("the plan is gone")?;
    let thread = start_thread(hub, &task, expected, StartedBy::Command)?;
    if !nonce.is_empty()
        && hub
            .store
            .find_by_nonce(thread, nonce)
            .is_some_and(|e| e.is_plan_start_choice() || e.pending_plan_feedback() == Some((bot, task_id)))
    {
        return Ok(None);
    }
    let data = json!({"text": text.trim(), "status": "sent", "planCommand": "start", "clientNonce": nonce});
    let (entry, added) = hub.add_user_entry(&Lane::main(thread), hub.store.live_turn(thread), &data, None)?;
    if !added {
        return Ok(Some(json!({"entry": entry, "reopened": null, "queued": null})));
    }
    let work = tasks::change_locked(hub, bot, |all| start_work(hub, bot, all, task.clone(), None, &[]));
    drop(guard);
    match work {
        Ok(work) => {
            report_work(hub, &work, StartedBy::Command);
            if let Some(card) = super::open_start_card(&hub.store, &task) {
                close(hub, bot, &task.id, &card, Some(START));
                captured(hub, Answer::Started);
            }
        }
        Err(error) => not_started(hub, &task, &error),
    }
    Ok(Some(json!({"entry": entry, "reopened": false, "queued": false})))
}

/// A notice in plan `task`'s thread: work the user asked for didn't start, and why.
fn not_started(hub: &Hub, task: &Task, error: &anyhow::Error) {
    tracing::warn!(task = %task.id, error = format!("{error:#}"), "plan work didn't start");
    if let Some(thread) = task.thread.as_deref() {
        let data = json!({"text": format!("Work didn't start: {error:#}"), "style": NoticeStyle::Error});
        hub.add_entry(&Lane::main(thread), EntryKind::Notice, hub.store.live_turn(thread), &data);
    }
}

fn start_thread<'a>(hub: &Hub, task: &'a Task, expected: Option<&str>, via: StartedBy) -> Result<&'a str> {
    ensure!(task.kind == Kind::Plan, "the plan is gone");
    super::super::thread::write_target(task, expected).inspect_err(|error| {
        if analytics::category(error) == "thread_changed" {
            analytics::capture(hub, Event::PlanWorkThreadChanged, Map::from_iter([("via".into(), json!(via))]));
        }
    })
}

struct Started {
    owner: BotConfig,
    task: Task,
    plan: Plan,
    ids: Vec<String>,
}

/// Queues the chosen plan and parts using the task snapshot validated under the box lock.
fn start_work(
    hub: &Hub,
    bot: &str,
    all: &mut Vec<Task>,
    task: Task,
    version: Option<i64>,
    parts: &[Part],
) -> Result<Started> {
    let owner = hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    let thread = task.thread.as_deref().context("the plan thread hasn't started")?;
    let Some(plan) = hub.store.plan(thread, version)? else { bail!("no plan is saved yet: ask for one first") };
    let folder = work_folder(&task, &owner);
    let ids = queue_work(all, &task.id, &folder, &plan, parts)?;
    Ok(Started { owner, task, plan, ids })
}

fn work_folder(task: &Task, owner: &BotConfig) -> String {
    task.copy_of.clone().unwrap_or_else(|| task.folder(owner))
}

fn queue_work(tasks: &mut Vec<Task>, task: &str, folder: &str, plan: &Plan, parts: &[Part]) -> Result<Vec<String>> {
    let from = FromPlan { task: task.to_owned(), version: plan.version };
    let mut made: Vec<Task> = if parts.is_empty() {
        vec![working(&plan.title, &super::prompts::work_brief(&plan.text, None))]
    } else {
        parts.iter().map(|p| working(&p.title, &super::prompts::work_brief(&plan.text, Some(&p.brief)))).collect()
    };
    for i in 0..parts.len() {
        made[i].after = follows(parts, i).map(|at| made[at].id.clone());
    }
    let front = tasks::front(tasks);
    for (i, work) in made.iter_mut().enumerate() {
        work.from_plan = Some(from.clone());
        work.setup.cwd = Some(folder.to_owned());
        work.order = front - i64::try_from(parts.len().saturating_sub(i)).unwrap_or(0);
    }
    let ids: Vec<String> = made.iter().map(|t| t.id.clone()).collect();
    tasks::find(tasks, task)?.started.extend(ids.iter().cloned());
    tasks.extend(made);
    Ok(ids)
}

fn report_work(hub: &Arc<Hub>, work: &Started, via: StartedBy) {
    let Started { owner, task, plan, ids } = work;
    captured_work_started(hub, plan.version, ids.len(), via);
    for (chat, data) in work_notices(&owner.id, task, plan, ids) {
        hub.add_entry(&Lane::main(chat), EntryKind::Notice, hub.store.live_turn(chat), &data);
    }
    super::super::dispatch(hub, &owner.id);
}

fn captured_work_started(hub: &Hub, version: i64, count: usize, via: StartedBy) {
    let properties = json!({"via": via, "threads": count, "version": version});
    analytics::capture(hub, Event::PlanWorkStarted, properties.as_object().cloned().unwrap_or_default());
    let added = json!({"outcome": "added", "after": false, "source": "bot", "kind": "work", "fromPlan": true});
    for _ in 0..count {
        analytics::capture(hub, Event::WorkAdded, added.as_object().cloned().unwrap_or_default());
    }
}

fn work_notices<'a>(owner: &'a str, task: &'a Task, plan: &Plan, ids: &[String]) -> Vec<(&'a str, Value)> {
    let link = json!({"id": task.id, "title": task.title});
    let owner_notice = json!({
        "text": format!("Working from plan · {}", plan.title), "style": NoticeStyle::Info, "planThread": link
    });
    let mut notices = vec![(owner, owner_notice)];
    if let Some(thread) = &task.thread {
        notices.push((thread, json!({"text": format!("Working · {} started", plan.title), "planWork": ids})));
    }
    notices
}

/// A working task waiting in the box, titled `title` with brief `brief`: the bot's own work.
fn working(title: &str, brief: &str) -> Task {
    let title: String = title.chars().take(super::MAX_TITLE).collect();
    Task::waiting(&title, brief, None, None, 0)
}
