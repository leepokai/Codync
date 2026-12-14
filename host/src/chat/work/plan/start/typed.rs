//! The user's typed answer, bound to one card until the Host settles it.

use super::{
    AS_ONE, Answer, NOT_YET, Part, StartedBy, captured, captured_work_started, queue_work, tasks, work_folder,
    work_notices,
};
use crate::LockExt;
use crate::agent::bot::NoticeStyle;
use crate::agent::{bot, shim};
use crate::analytics::{self, Event};
use crate::chat::work::{Kind, Status};
use crate::chat::{decision, messages};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Lane, Plan, Store, now_ms};
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::oneshot;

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

pub(in crate::chat::work) fn queue_typed_choice(hub: &Arc<Hub>, thread: &BotConfig, entry: &Entry) -> Result<()> {
    let (release, ready) = oneshot::channel();
    messages::hand_on_when(hub, thread, entry, Some(ready))?;
    hub.work.start_choice_handoffs.locked().insert(entry.id.clone(), release);
    Ok(())
}

pub(crate) fn restore_typed_choices(hub: &Arc<Hub>) -> Result<HashSet<String>> {
    let mut deferred_cards = HashSet::new();
    // Do not expire an untouched authorization before checking whether its exact choice was saved.
    for entry in hub.store.unrestored_plan_start_choices()? {
        if let Err(error) = settle(hub, &entry.id, ChoiceAttempt::Restart) {
            tracing::warn!(entry = %entry.id, thread = %entry.bot_id, error = format!("{error:#}"), "couldn't recover a saved Start Work choice");
            if entry.pending_plan_start_choice()
                && entry.data["status"] == "queued"
                && entry.data["removed"] != true
                && let Some(card) = entry.data["planStartChoice"]["cardId"].as_str()
            {
                deferred_cards.insert(card.to_owned());
                analytics::capture(hub, Event::PlanStartChoiceRecoveryDeferred, Map::new());
            }
        }
    }
    Ok(deferred_cards)
}

pub(in crate::chat::work) fn apply_typed_choice(
    hub: &Arc<Hub>,
    entry: &Entry,
    attempt: ChoiceAttempt,
) -> Result<Entry> {
    settle(hub, &entry.id, attempt)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::chat::work) enum ChoiceAttempt {
    Original,
    Retry,
    Restart,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum HandoffOutcome {
    RetryReleased,
    ActorClosed,
}

struct Started {
    owner: BotConfig,
    task: tasks::Task,
    plan: Plan,
    ids: Vec<String>,
}

enum Settlement {
    Answered(Option<Box<Started>>),
    ReceiptOnly,
    Unapplied(Unapplied),
}

fn settle(hub: &Arc<Hub>, id: &str, attempt: ChoiceAttempt) -> Result<Entry> {
    let (result, release) = {
        let _box = hub.work.boxes.locked();
        let mut handoffs = hub.work.start_choice_handoffs.locked();
        let live = attempt != ChoiceAttempt::Restart && handoffs.contains_key(id);
        let result = commit_locked(hub, id, attempt, live);
        // A retry's failed write must not cancel the original send's gate.
        let release =
            if live && (result.is_ok() || attempt == ChoiceAttempt::Original) { handoffs.remove(id) } else { None };
        (result, release)
    };
    let (entry, settled) = result?;
    match settled {
        Settlement::Answered(work) => {
            hub.emit_bot(&entry.bot_id);
            if let Some(work) = work {
                captured_work_started(hub, work.plan.version, work.ids.len(), StartedBy::Card);
                captured(hub, Answer::Started);
                if attempt != ChoiceAttempt::Restart {
                    crate::chat::work::dispatch(hub, &work.owner.id);
                }
            } else {
                captured(hub, Answer::NotYet);
            }
        }
        Settlement::Unapplied(reason) => report_unapplied(hub, &entry, reason),
        Settlement::ReceiptOnly => {}
    }
    if let Some(release) = release
        && entry.queued_applied_plan_start_choice()
    {
        let outcome = if release.send(()).is_err() {
            Some(HandoffOutcome::ActorClosed)
        } else {
            (attempt == ChoiceAttempt::Retry).then_some(HandoffOutcome::RetryReleased)
        };
        if let Some(outcome) = outcome {
            analytics::capture(
                hub,
                Event::PlanStartChoiceHandoff,
                Map::from_iter([("outcome".into(), json!(outcome))]),
            );
        }
    }
    Ok(entry)
}

fn commit_locked(hub: &Hub, id: &str, attempt: ChoiceAttempt, live: bool) -> Result<(Entry, Settlement)> {
    // Freeze the card (including rewind), latest save, and live bot configs until the transaction commits.
    let _emit = hub.emit_lock.locked();
    let mut entry = hub.store.read_entry(id)?.context("the Start Work reply is gone")?;
    if !entry.pending_plan_start_choice() {
        if attempt == ChoiceAttempt::Restart && entry.data["status"] == "queued" {
            let applied = entry.data["planStartChoice"]["outcome"] == "applied";
            let box_row = if applied { finish_saved_plan(hub, &entry)? } else { None };
            entry.data["status"] = if applied { "sent" } else { "failed" }.into();
            entry = write_receipt(hub, entry, None, box_row.as_slice(), &[])?;
        }
        return Ok((entry, Settlement::ReceiptOnly));
    }
    let mut card = None;
    let mut box_row = Vec::new();
    let settled = if let Ok(intent) = serde_json::from_value::<Intent>(entry.data["planStartChoice"].clone()) {
        let mut all = tasks::read(&hub.store, &intent.bot_id)?;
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
                let task = tasks::find(&mut all, &intent.task_id)?;
                task.start_card = None;
                if attempt == ChoiceAttempt::Restart && work.is_some() {
                    finish_interrupted_plan(&hub.store, task, &entry.bot_id);
                }
                decision::mark_answered(&mut open.data, &intent.choice, None);
                card = Some(open);
                box_row.push((tasks::key(&intent.bot_id), serde_json::to_string(&all)?));
                Settlement::Answered(work)
            }
            Ok(Validated::AlreadyAnswered) => Settlement::ReceiptOnly,
            Err(reason) => Settlement::Unapplied(reason),
        }
    } else {
        Settlement::Unapplied(Unapplied::Ambiguous)
    };
    if let Settlement::Unapplied(reason) = settled {
        mark_unapplied(&mut entry, reason);
    } else {
        entry.data["planStartChoice"]["outcome"] = json!(Outcome::Applied);
        if !live || matches!(settled, Settlement::ReceiptOnly) {
            entry.data["status"] = "sent".into();
        }
    }
    let notices = if let Settlement::Answered(Some(work)) = &settled {
        work_notices(&work.owner.id, &work.task, &work.plan, &work.ids)
    } else {
        Vec::new()
    };
    Ok((write_receipt(hub, entry, card, &box_row, &notices)?, settled))
}

fn finish_saved_plan(hub: &Hub, entry: &Entry) -> Result<Option<(String, String)>> {
    let Ok(intent) = serde_json::from_value::<Intent>(entry.data["planStartChoice"].clone()) else { return Ok(None) };
    if intent.choice == NOT_YET
        || hub.store.plan(&entry.bot_id, None)?.is_none_or(|plan| plan.version != intent.version)
    {
        return Ok(None);
    }
    let mut all = tasks::read(&hub.store, &intent.bot_id)?;
    let Some(task) = all.iter_mut().find(|task| {
        task.id == intent.task_id
            && task.kind == Kind::Plan
            && task.thread.as_deref() == Some(entry.bot_id.as_str())
            && task.start_card.is_none()
            && !task.started.is_empty()
    }) else {
        return Ok(None);
    };
    if !finish_interrupted_plan(&hub.store, task, &entry.bot_id) {
        return Ok(None);
    }
    Ok(Some((tasks::key(&intent.bot_id), serde_json::to_string(&all)?)))
}

fn finish_interrupted_plan(store: &Store, task: &mut tasks::Task, thread: &str) -> bool {
    if task.status != Status::Working || bot::resumable(store, thread) || shim::left_running(store, thread) {
        return false;
    }
    // The approved work replaces restarting the draft, whose original thread still holds its receipt and links.
    task.status = Status::Done;
    task.ended_at = Some(now_ms());
    task.settling = None;
    true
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

fn write_receipt(
    hub: &Hub,
    entry: Entry,
    card: Option<Entry>,
    box_row: &[(String, String)],
    notices: &[(&str, Value)],
) -> Result<Entry> {
    let updates: Vec<_> = std::iter::once(entry).chain(card).map(|e| (e.id, e.data)).collect();
    hub.write_entries_with_kv(&updates, &[], box_row, notices)?
        .into_iter()
        .next()
        .context("the Start Work reply is gone")
}

fn mark_unapplied(entry: &mut Entry, reason: Unapplied) {
    entry.data["status"] = "failed".into();
    entry.data["planStartChoice"]["outcome"] = json!(Outcome::Unapplied);
    entry.data["planStartChoice"]["reason"] = json!(reason);
}

pub(in crate::chat::work) fn reject_typed_choice(hub: &Hub, entry: &Entry) {
    hub.work.start_choice_handoffs.locked().remove(&entry.id);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::work::Source;
    use crate::chat::work::plan::plan_task;
    use crate::chat::work::plan::tests::{durable_plan_fixture, plan_with_start_card, save_unsettled_choice};

    #[test]
    fn work_notices_survive_a_crash_at_typed_choice_commit_without_replay() {
        durable_plan_fixture(check_work_notices_after_typed_choice_commit);
    }

    async fn check_work_notices_after_typed_choice_commit(dir: &std::path::Path, open: &dyn Fn() -> Arc<Hub>) {
        let hub = open();
        let (thread, card) = plan_with_start_card(&hub);
        let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
        owner.max_threads = Some(0);
        hub.store.save_bot(&owner).unwrap();
        tasks::change(&hub, "b1", |all| {
            let task = tasks::find(all, "p1")?;
            task.status = Status::Working;
            task.source = Source::Bot;
            Ok(())
        })
        .unwrap();
        let saved = save_unsettled_choice(&hub, &thread, &card);
        let db = rusqlite::Connection::open(dir.join("test.db")).unwrap();
        db.execute_batch(
            "CREATE TRIGGER refuse_notice BEFORE INSERT ON entries WHEN json_type(NEW.data, '$.planWork') = 'array'
             BEGIN SELECT RAISE(ABORT, 'fixture plan notice failure'); END;",
        )
        .unwrap();
        let reports = |hub: &Hub, chat: &str, text: &str| {
            hub.store
                .history(chat, i64::MAX, 20)
                .unwrap()
                .into_iter()
                .filter(|e| e.data["text"] == text)
                .collect::<Vec<_>>()
        };
        let owner_text = "Working from plan · Login";
        let plan_text = "Working · Login started";
        let commit_live = || {
            let _box = hub.work.boxes.locked();
            commit_locked(&hub, &saved.id, ChoiceAttempt::Original, true)
        };
        let Err(error) = commit_live() else { panic!("expected the notice insert to fail") };
        assert!(format!("{error:#}").contains("fixture plan notice failure"));
        assert!(hub.store.entry(&saved.id).unwrap().pending_plan_start_choice());
        assert!(hub.store.entry(&card).unwrap().waits_on_user());
        assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, [] as [String; 0]);
        assert!(reports(&hub, "b1", owner_text).is_empty());
        db.execute_batch("DROP TRIGGER refuse_notice;").unwrap();
        drop(db);

        // Stop at the commit, before dispatch, the actor release or analytics capture.
        let (receipt, _) = commit_live().unwrap();
        assert_eq!(receipt.data["status"], "queued");
        let started = plan_task(&hub.store, "b1", "p1").unwrap().started;
        assert_eq!(started.len(), 1);
        drop(hub);

        let mut first_reports = None;
        for _ in 0..2 {
            let next = open();
            assert!(restore_typed_choices(&next).unwrap().is_empty());
            let events = next.analytics.take_events();
            assert!(events.iter().all(|e| !matches!(
                e["event"].as_str(),
                Some("plan_work_started" | "plan_work_answered" | "work_added")
            )));
            next.start().unwrap();
            assert_eq!(next.store.entry(&saved.id).unwrap().data["status"], "sent");
            let plan = plan_task(&next.store, "b1", "p1").unwrap();
            assert_eq!(plan.started, started);
            assert_eq!(plan.status, Status::Done);
            assert_eq!(plan.thread.as_deref(), Some(thread.id.as_str()));
            assert!(!crate::chat::messages::left_queued(&next).iter().any(|e| e.id == saved.id));
            let owner_notices = reports(&next, "b1", owner_text);
            let plan_notices = reports(&next, &thread.id, plan_text);
            assert_eq!(owner_notices.len(), 1);
            assert_eq!(plan_notices.len(), 1);
            let (owner_notice, plan_notice) = (&owner_notices[0], &plan_notices[0]);
            assert_eq!(owner_notice.data["planThread"], json!({"id": "p1", "title": "Login"}));
            assert_eq!(owner_notice.data["style"], "info");
            assert_eq!(plan_notice.data["planWork"], json!(started));
            assert!(owner_notice.seq < plan_notice.seq && owner_notice.rev < plan_notice.rev);
            let observed = (owner_notice.id.clone(), plan_notice.id.clone());
            assert_eq!(*first_reports.get_or_insert_with(|| observed.clone()), observed);
            next.shutdown().await;
        }
    }
}
