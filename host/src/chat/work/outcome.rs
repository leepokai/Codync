//! What a thread reported, copied to the page of whoever handed its work out: a notice, so unread prompt history never
//! replays it. The brief and what was said since are the task's own (`later`), never copied.
use super::external::{Asked, StartedBy};
use super::tasks::{self, Status};
use super::{Report, Task, level, names};
use crate::{
    chat::team::{RequestStatus, conversation},
    hub::Hub,
    store::{BotConfig, EntryKind, Lane, rounds::records::of_work},
};
use anyhow::Result;
use codync_network::Access;
use serde_json::{Value, json};

/// What `task`'s bot has `thread` told in `data` leads to their conversation: a word of its bot's, never one of the
/// talks that brought nothing.
pub(super) fn from_bot(hub: &Hub, thread: &BotConfig, task: &Task, data: &mut Value) -> Result<()> {
    if task.chat.group().is_none() && task.source.is_bot() {
        let owner = thread.owner();
        let talk = conversation::handed(hub, owner, &thread.id, &task.id)?;
        data["conversation"] = json!({"id": talk.id, "name": hub.bot_name(owner), "brought": true});
    }
    Ok(())
}

/// Puts what `thread` reported (`source`: which report) on `page`, once.
fn mirror(hub: &Hub, page: &str, thread: &str, source: &str, text: &str, access: Access) -> Result<()> {
    let mut data = json!({"author": thread, "exchange": "report", "text": text});
    level::stamp(&mut data, access);
    names::sign(hub, thread, &mut data);
    let key = format!("exchange:{page}:report:{source}");
    hub.add_entry_once(&key, &Lane::main(page), EntryKind::Notice, hub.store.max_turn(page) + 1, &data).inspect_err(
        |_| crate::analytics::capture(hub, crate::analytics::Event::ExchangeRecordFailed, serde_json::Map::new()),
    )?;
    Ok(())
}

pub(super) fn reported(hub: &Hub, group: &str, task: &Task, report: &Report) -> Result<()> {
    if let Some(thread) = task.thread.as_deref() {
        let words = if report.stayed_done {
            super::prompts::report_words(report)
        } else {
            report.outcome.as_ref().unwrap_or_else(|reason| reason).clone()
        };
        // Handed out again after a restart, it is there already.
        let source = format!("{}:{}", task.id, report.at);
        mirror(hub, group, thread, &source, &words, report.access())?;
    }
    Ok(())
}

/// The conversation of app `by` and the thread `thread` it started, which `task` opened, with a capsule in the thread
/// that leads to it and follows the task. The thread is its side itself, as one its bot handed out is.
fn with_app(hub: &Hub, thread: &BotConfig, by: &StartedBy, task: &Task) -> Result<BotConfig> {
    let talk = conversation::with_app(hub, thread, by, &task.id)?;
    hub.change_rounds(|c| {
        let to = json!({"id": talk.id, "name": by.label});
        c.capsule(&thread.id, &of_work(&task.id), &talk.id, c.max_turn(&thread.id)?, &to)?;
        c.show_work(&task.id, &task.title, task.status.as_work())
    })?;
    Ok(talk)
}

/// The conversation of app `by` with `thread`, which it started on `task`, is there from the start ([`with_app`]). The
/// thread works without it, so one that can't be opened is only logged.
pub(super) fn opened_by_app(hub: &Hub, thread: &BotConfig, by: &StartedBy, task: &Task) {
    if let Err(error) = with_app(hub, thread, by, task) {
        tracing::warn!(
            task = task.id,
            error = format!("{error:#}"),
            "couldn't open an app's conversation with its thread"
        );
    }
}

/// How `task`, a thread an app started, ended, as the app hears it.
// interface-text-ok: the app that started the thread reads it
fn app_outcome(task: &Task) -> (RequestStatus, std::borrow::Cow<'_, str>) {
    if let Some(failed) = &task.resume_failed {
        let words = super::prompts::resume_failed_words(&task.title, &failed.detail);
        return (RequestStatus::Failed, std::borrow::Cow::Owned(words));
    }
    let result = task.result.as_deref().unwrap_or_default();
    match task.status {
        Status::Done => (RequestStatus::Completed, std::borrow::Cow::Borrowed(result)),
        Status::Failed => (RequestStatus::Failed, std::borrow::Cow::Borrowed(result)),
        _ => (
            RequestStatus::Cancelled,
            std::borrow::Cow::Borrowed("The thread was stopped before it finished. Partial work may have happened."),
        ),
    }
}

/// `task`, a thread of `bot`'s an app started, ended: what it came to is its answer in their conversation.
pub(super) fn app_ended(hub: &Hub, bot: &str, task: &Task) {
    let (_, words) = app_outcome(task);
    let thread = task.thread.as_deref().and_then(|id| hub.store.bot(id).ok().flatten()).map(|row| row.config);
    let (Some(thread), Some(by)) = (thread, task.started_by.as_ref()) else { return };
    let source = if task.resume_failed.is_some() {
        format!("{}:resume-failed:{}", task.id, task.started_at.unwrap_or(task.created_at))
    } else {
        format!("{}:{}", task.id, task.ended_at.unwrap_or(task.created_at))
    };
    let kept = conversation::with_app(hub, &thread, by, &task.id)
        .and_then(|talk| mirror(hub, &talk.id, &thread.id, &source, &words, by.level.ceiling()));
    if let Err(error) = kept {
        tracing::warn!(bot, task = task.id, error = format!("{error:#}"), "couldn't record how an app's thread ended");
    }
}

/// What `task` came to as it ended ([`app_ended`]) answers each message its app sent into it since its last end
/// (`asked`). Never under the box's lock: a letter a full mailbox drops for one is answered to its sender, which takes
/// that lock.
pub(super) fn app_answered(hub: &Hub, task: &Task, asked: &[Asked]) {
    let (status, words) = app_outcome(task);
    crate::chat::team::assistant::thread_answered(hub, asked, &task.id, status, &words);
}

/// No turn of `thread` could be held to its messages `entries`, so its agent never had them: the app that sent one into
/// the thread it started (`asked`) hears that now, not what the thread comes to without it.
pub(super) fn not_held(hub: &Hub, thread: &BotConfig, entries: &[String]) {
    // interface-text-ok: the agent reads it
    let words = "That thread's agent has no mode careful enough to handle this message (cant_hold): nothing was done \
                 with it.";
    let failed = tasks::change(hub, thread.owner(), |tasks| {
        let Some(task) = tasks::of_thread_mut(tasks, &thread.id) else { return Ok(None) };
        let failed: Vec<Asked> = task.asked.extract_if(.., |asked| entries.contains(&asked.entry)).collect();
        Ok(Some((task.id.clone(), failed)))
    });
    match failed {
        Ok(Some((task, asked))) => {
            crate::chat::team::assistant::thread_answered(hub, &asked, &task, RequestStatus::Failed, words);
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(thread = %thread.id, error = format!("{error:#}"), "couldn't tell an app its message failed");
        }
    }
}

/// `tasks` went with their deleted bot: whatever the apps that wrote into their threads still waited for (`asked`) ends
/// here.
pub(super) fn deleted(hub: &Hub, tasks: &[Task]) {
    // interface-text-ok: the agent reads it
    let words = "The thread was deleted with its bot before it answered. Partial work may have happened.";
    for task in tasks {
        crate::chat::team::assistant::thread_answered(hub, &task.asked, &task.id, RequestStatus::Cancelled, words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{
        calls::context::tests::{bot, hub},
        team::conclusion::timeline,
    };
    #[tokio::test]
    async fn repeated_report_is_one_visible_original_and_never_prompt_history() {
        let hub = hub();
        let owner = bot("a", "Bot", "/nowhere");
        let thread = BotConfig { thread_of: Some("a".into()), ..bot("t", "Bot", "/nowhere") };
        for cfg in [&owner, &thread] {
            hub.store.save_bot(cfg).unwrap();
        }
        hub.store.kv_set_json("work.a",&json!([{"id":"task","title":"#1425 docs cleanup","brief":"docs","status":"done","order":1,"createdAt":0,"thread":"t"}])).unwrap();
        let talk = conversation::handed(&hub, "a", "t", "task").unwrap();
        let meta = conversation::wire(&hub, &talk);
        let sides =
            json!([{"id": "a", "name": "Bot", "bot": "a"}, {"id": "t", "name": "#1425 docs cleanup", "bot": "a"}]);
        assert_eq!(meta["sides"], sides);
        for _ in 0..2 {
            mirror(&hub, &talk.id, "t", "task:1", "done", Access::Ask).unwrap();
        }
        let rows = hub.store.history(&talk.id, i64::MAX, 20).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(level::of(&rows[0].data), Access::Ask);
        assert!(hub.store.messages_after(&Lane::main(&talk.id), 0, 20).unwrap().is_empty());
        let visible = timeline::wire(&hub.store, &rows[0]);
        assert_eq!(visible["data"]["author"], "t");
        assert_eq!(visible["kind"], "agent");
    }

    /// No client lists a thread, so a message of one that doesn't name it reads "A deleted bot". Its report is written
    /// once its task has ended.
    #[tokio::test]
    async fn an_ended_threads_message_names_it_until_it_is_removed() {
        let hub = hub();
        let thread = BotConfig { thread_of: Some("a".into()), ..bot("t", "Bot", "/nowhere") };
        for cfg in [&bot("a", "Bot", "/nowhere"), &thread] {
            hub.store.save_bot(cfg).unwrap();
        }
        let task = json!({"id":"task","title":"Docs cleanup","brief":"docs","status":"done","order":1,"createdAt":0,"endedAt":5,"thread":"t"});
        hub.store.kv_set_json("work.a", &json!([task])).unwrap();
        let talk = conversation::handed(&hub, "a", "t", "task").unwrap();
        mirror(&hub, &talk.id, "t", "task:5", "done", Access::Allow).unwrap();
        let mut row = hub.store.history(&talk.id, i64::MAX, 20).unwrap().remove(0);
        let named = json!({"taskId":"task","title":"Docs cleanup","botId":"a"});
        assert_eq!(row.data["fromThread"], named);

        // One an earlier host saved without the name gets it as it is read, its task in the box or archived.
        row.data.as_object_mut().unwrap().remove("fromThread");
        let read = || timeline::wire(&hub.store, &row)["data"]["fromThread"].clone();
        assert_eq!(read(), named);
        hub.store.kv_set_json("work.a", &json!([])).unwrap();
        hub.store.archive_tasks("a", &[("task".into(), Some("t".into()), 5, task.to_string())]).unwrap();
        hub.store.park_thread(&thread).unwrap();
        assert_eq!(read(), named);

        hub.store.unpark_thread("t").unwrap();
        hub.store.delete_bot("t").unwrap();
        assert!(read().is_null(), "a removed thread has no name");
    }

    #[test]
    fn a_reopened_app_thread_that_cannot_start_tells_the_app_the_missing_folder() {
        let mut task: Task = serde_json::from_value(json!({
            "id": "task", "title": "Docs cleanup", "brief": "docs", "status": "done", "order": 1,
            "createdAt": 0, "endedAt": 5, "result": "All done."
        }))
        .unwrap();
        task.resume_failed =
            Some(tasks::ResumeFailed { detail: "folder /gone/dir does not exist".into(), reason: "missing_folder" });
        let (status, words) = app_outcome(&task);
        assert_eq!(status, RequestStatus::Failed);
        assert!(words.contains("/gone/dir") && words.contains("still done with its result"), "{words}");
    }
}
