//! The user's typed answer, bound to one card until the Host settles it.

use super::{AS_ONE, Answer, NOT_YET, Part, StartedBy, captured, queue_work, report_work, tasks, work_folder};
use crate::LockExt;
use crate::agent::bot::NoticeStyle;
use crate::analytics::{self, Event};
use crate::chat::decision;
use crate::chat::work::{Kind, Status};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Lane, Plan};
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::Arc;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Intent {
    bot_id: String,
    task_id: String,
    card_id: String,
    version: i64,
    choice: String,
    folder: String,
    starts: Option<usize>,
    outcome: Outcome,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Pending,
    Applied,
    Unapplied,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Unapplied {
    CardExpired,
    TargetChanged,
    Ambiguous,
    HandoffFailed,
}

impl Unapplied {
    fn text(self) -> &'static str {
        match self {
            Self::CardExpired => "the Start Work card is no longer open",
            Self::TargetChanged => "the plan or work target changed",
            Self::Ambiguous => "Codync could not verify whether the choice was used; check the plan before retrying",
            Self::HandoffFailed => "Codync could not finish handing off the choice",
        }
    }
}

pub(super) fn mark_intent(
    data: &mut Value,
    owner: &BotConfig,
    task: &tasks::Task,
    card: &Entry,
    choice: &str,
) -> Result<()> {
    let start = &card.data["planStart"];
    let starts = (task.status == Status::Done || task.status.live())
        .then(|| start["starts"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(task.started.len()));
    data["planStartChoice"] = serde_json::to_value(Intent {
        bot_id: owner.id.clone(),
        task_id: task.id.clone(),
        card_id: card.id.clone(),
        version: start["version"].as_i64().context("the Start Work card has no plan version")?,
        choice: choice.to_owned(),
        folder: start["folder"].as_str().map_or_else(|| work_folder(task, owner), str::to_owned),
        starts,
        outcome: Outcome::Pending,
    })?;
    Ok(())
}

pub(in crate::chat::work) fn choice_belongs_to(entry: &Entry, bot: &str, task: &str) -> bool {
    let intent = &entry.data["planStartChoice"];
    intent["botId"] == bot && intent["taskId"] == task
}

pub(crate) fn restore_typed_choices(hub: &Arc<Hub>) -> Result<()> {
    // Do not expire an untouched authorization before checking whether its exact choice was saved.
    for entry in hub.store.unrestored_plan_start_choices()? {
        settle(hub, &entry.id, When::Restart)?;
    }
    Ok(())
}

pub(in crate::chat::work) fn apply_typed_choice(hub: &Arc<Hub>, entry: &Entry, echo: bool) -> Result<Entry> {
    settle(hub, &entry.id, if echo { When::Live } else { When::Retry })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    Live,
    Retry,
    Restart,
}

struct Started {
    owner: BotConfig,
    task: tasks::Task,
    plan: Plan,
    ids: Vec<String>,
}

enum Settlement {
    Answered(Option<Box<Started>>),
    AlreadyAnswered,
    Unapplied(Unapplied),
}

fn settle(hub: &Arc<Hub>, id: &str, when: When) -> Result<Entry> {
    let (entry, settled) = {
        let _box = hub.work.boxes.locked();
        // Freeze the card (including rewind), latest save, and live bot configs until the transaction commits.
        let _emit = hub.emit_lock.locked();
        let mut entry = hub.store.read_entry(id)?.context("the Start Work reply is gone")?;
        if !entry.pending_plan_start_choice() {
            if when == When::Restart && entry.data["status"] == "queued" {
                entry.data["status"] =
                    if entry.data["planStartChoice"]["outcome"] == "applied" { "sent" } else { "failed" }.into();
                entry = write_receipt(hub, entry, None, &[])?;
            }
            return Ok(entry);
        }
        let mut card = None;
        let mut box_row = Vec::new();
        let settled = if let Ok(intent) = serde_json::from_value::<Intent>(entry.data["planStartChoice"].clone()) {
            let mut all = tasks::load(&hub.store, &intent.bot_id);
            let result = validate(hub, &entry, &intent, &all)?;
            match result {
                Ok(Validated::Pending(target)) => {
                    let Target { card: mut open, owner, task, plan, parts } = *target;
                    let work = if intent.choice == NOT_YET {
                        None
                    } else {
                        let ids = queue_work(&mut all, &intent.task_id, &intent.folder, &plan, &parts)?;
                        Some(Box::new(Started { owner, task, plan, ids }))
                    };
                    tasks::find(&mut all, &intent.task_id)?.start_card = None;
                    decision::mark_answered(&mut open.data, &intent.choice, None);
                    card = Some(open);
                    box_row.push((tasks::key(&intent.bot_id), serde_json::to_string(&all)?));
                    Settlement::Answered(work)
                }
                Ok(Validated::AlreadyAnswered) => Settlement::AlreadyAnswered,
                Err(reason) => Settlement::Unapplied(reason),
            }
        } else {
            Settlement::Unapplied(Unapplied::Ambiguous)
        };
        if let Settlement::Unapplied(reason) = settled {
            mark_unapplied(&mut entry, reason);
        } else {
            entry.data["planStartChoice"]["outcome"] = json!(Outcome::Applied);
            if when != When::Live {
                entry.data["status"] = "sent".into();
            }
        }
        (write_receipt(hub, entry, card, &box_row)?, settled)
    };
    match settled {
        Settlement::Answered(work) => {
            hub.emit_bot(&entry.bot_id);
            if let Some(work) = work {
                report_work(hub, &work.owner, &work.task, &work.plan, &work.ids, StartedBy::Card);
                captured(hub, Answer::Started);
                if when != When::Restart {
                    crate::chat::work::dispatch(hub, &work.owner.id);
                }
            } else {
                captured(hub, Answer::NotYet);
            }
        }
        Settlement::Unapplied(reason) => report_unapplied(hub, &entry, reason),
        Settlement::AlreadyAnswered => {}
    }
    Ok(entry)
}

struct Target {
    card: Entry,
    owner: BotConfig,
    task: tasks::Task,
    plan: Plan,
    parts: Vec<Part>,
}

enum Validated {
    Pending(Box<Target>),
    AlreadyAnswered,
}

fn validate(hub: &Hub, entry: &Entry, intent: &Intent, all: &[tasks::Task]) -> Result<Result<Validated, Unapplied>> {
    let Some(card) = hub.store.read_entry(&intent.card_id)? else { return Ok(Err(Unapplied::CardExpired)) };
    if card.bot_id != entry.bot_id || card.data["planStart"]["version"].as_i64() != Some(intent.version) {
        return Ok(Err(Unapplied::TargetChanged));
    }
    if card.data["status"] == "answered" && card.data["selected"] == intent.choice {
        return Ok(Ok(Validated::AlreadyAnswered));
    }
    if !card.waits_on_user() {
        return Ok(Err(Unapplied::CardExpired));
    }
    if entry.data["removed"] == true || entry.data["status"] != "queued" {
        return Ok(Err(Unapplied::Ambiguous));
    }
    let Some(thread) = hub.store.bot(&entry.bot_id)?.filter(|r| !r.deleted).map(|r| r.config) else {
        return Ok(Err(Unapplied::TargetChanged));
    };
    let Some(owner) = hub.store.bot(&intent.bot_id)?.filter(|r| !r.deleted).map(|r| r.config) else {
        return Ok(Err(Unapplied::TargetChanged));
    };
    let Some(task) = all.iter().find(|task| task.id == intent.task_id) else {
        return Ok(Err(Unapplied::TargetChanged));
    };
    let plan = hub.store.plan(&thread.id, None)?.filter(|plan| plan.version == intent.version);
    let same_task = task.kind == Kind::Plan
        && task.thread.as_deref() == Some(&thread.id)
        && intent.starts.is_some()
        && (task.status == Status::Done || task.status.live());
    let Some(plan) = plan.filter(|_| {
        same_task
            && thread.plan
            && thread.thread_of.as_deref() == Some(&owner.id)
            && work_folder(task, &owner) == intent.folder
    }) else {
        return Ok(Err(Unapplied::TargetChanged));
    };
    if task.start_card.as_deref().is_some_and(|id| id != card.id) {
        return Ok(Err(Unapplied::TargetChanged));
    }
    if task.start_card.is_none() || Some(task.started.len()) != intent.starts {
        return Ok(Err(Unapplied::Ambiguous));
    }
    if decision::pick(&decision::choices(&card), &intent.choice, false).as_deref() != Some(&intent.choice) {
        return Ok(Err(Unapplied::Ambiguous));
    }
    let parts = if intent.choice == AS_ONE || intent.choice == NOT_YET {
        Vec::new()
    } else if let Ok(parts) = serde_json::from_value(card.data["planStart"]["parts"].clone()) {
        parts
    } else {
        return Ok(Err(Unapplied::Ambiguous));
    };
    Ok(Ok(Validated::Pending(Box::new(Target { card, owner, task: task.clone(), plan, parts }))))
}

fn write_receipt(hub: &Hub, entry: Entry, card: Option<Entry>, box_row: &[(String, String)]) -> Result<Entry> {
    let updates: Vec<_> = std::iter::once(entry).chain(card).map(|e| (e.id, e.data)).collect();
    hub.write_entries_with_kv(&updates, &[], box_row)?.into_iter().next().context("the Start Work reply is gone")
}

fn mark_unapplied(entry: &mut Entry, reason: Unapplied) {
    entry.data["status"] = "failed".into();
    entry.data["planStartChoice"]["outcome"] = json!(Outcome::Unapplied);
    entry.data["planStartChoice"]["reason"] = json!(reason);
}

pub(in crate::chat::work) fn reject_typed_choice(hub: &Hub, entry: &Entry) {
    let reason = Unapplied::HandoffFailed;
    let rejected = hub.edit_entry(&entry.id, |current| {
        if !current.pending_plan_start_choice() {
            return Ok(false);
        }
        mark_unapplied(current, reason);
        Ok(true)
    });
    match rejected {
        Ok(current) if current.data["planStartChoice"]["reason"] == json!(reason) => {
            report_unapplied(hub, &current, reason);
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't settle an unaccepted Start Work choice"),
    }
}

fn report_unapplied(hub: &Hub, entry: &Entry, reason: Unapplied) {
    analytics::capture(hub, Event::PlanStartChoiceUnapplied, Map::from_iter([("reason".into(), json!(reason))]));
    if entry.data["removed"] != true {
        let data =
            json!({"text": format!("Start Work choice not applied: {}.", reason.text()), "style": NoticeStyle::Error});
        hub.add_entry(&Lane::main(&entry.bot_id), EntryKind::Notice, hub.store.live_turn(&entry.bot_id), &data);
    }
}
