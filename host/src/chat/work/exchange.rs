//! Display copies of real deliveries. Store notices so unread prompt history never replays them.
use super::{Report, Task, level, thread_reply};
use crate::{
    chat::team::conversation,
    hub::Hub,
    store::{BotConfig, EntryKind, Lane},
};
use anyhow::Result;
use codync_network::Access;
use serde_json::{Value, json};

pub(super) fn incoming(hub: &Hub, thread: &BotConfig, task: &Task, data: &mut Value) -> Result<Option<String>> {
    if task.chat.group().is_some() || !task.source.is_bot() {
        return Ok(None);
    }
    let owner = thread.owner();
    let talk = conversation::handed(hub, owner, &thread.id, &task.id)?;
    data["conversation"] = json!({"id":talk.id,"name":hub.bot_name(owner),"incoming":true,"status":"completed"});
    Ok(Some(talk.id))
}

pub(super) fn mirror(
    hub: &Hub,
    group: &str,
    author: &str,
    source: &str,
    kind: &str,
    text: &str,
    access: Access,
) -> Result<()> {
    let mut data = json!({"author":author,"exchange":kind,"text":text});
    level::stamp(&mut data, access);
    thread_reply::sign(hub, author, &mut data);
    let key = format!("exchange:{group}:{kind}:{source}");
    hub.add_entry_once(&key, &Lane::main(group), EntryKind::Notice, hub.store.max_turn(group) + 1, &data).inspect_err(
        |_| {
            let props = json!({"kind":kind});
            crate::analytics::capture(
                hub,
                crate::analytics::Event::ExchangeRecordFailed,
                props.as_object().cloned().unwrap_or_default(),
            );
        },
    )?;
    Ok(())
}

pub(super) fn assigned(hub: &Hub, group: &str, bot: &str, task: &Task) -> Result<()> {
    mirror(hub, group, bot, &task.id, "assignment", &task.brief, Access::Allow)?;
    for (i, text) in task.relayed.iter().enumerate() {
        mirror(hub, group, bot, &format!("{}:{i}", task.id), "followup", text, Access::Allow)?;
    }
    Ok(())
}

pub(super) fn reported(hub: &Hub, group: &str, task: &Task, report: &Report) -> Result<()> {
    if let Some(thread) = task.thread.as_deref() {
        let source = format!("{}:{}", task.id, task.ended_at.unwrap_or(task.created_at));
        let words = report.outcome.as_ref().unwrap_or_else(|reason| reason);
        mirror(hub, group, thread, &source, "report", words, report.access())?;
    }
    Ok(())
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
        let owner = bot("a", "Bot", "/tmp");
        let thread = BotConfig { thread_of: Some("a".into()), ..bot("t", "Bot", "/tmp") };
        for cfg in [&owner, &thread] {
            hub.store.save_bot(cfg).unwrap();
        }
        hub.store.kv_set_json("work.a",&json!([{"id":"task","title":"#1425 docs cleanup","brief":"docs","status":"done","order":1,"createdAt":0,"thread":"t"}])).unwrap();
        let talk = conversation::handed(&hub, "a", "t", "task").unwrap();
        let meta = conversation::wire(&hub, &talk);
        assert_eq!(meta["counterparts"]["a"], "#1425 docs cleanup");
        assert_eq!(meta["counterparts"]["t"], "Bot");
        for _ in 0..2 {
            mirror(&hub, &talk.id, "t", "task:1", "report", "done", Access::Ask).unwrap();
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
        let thread = BotConfig { thread_of: Some("a".into()), ..bot("t", "Bot", "/tmp") };
        for cfg in [&bot("a", "Bot", "/tmp"), &thread] {
            hub.store.save_bot(cfg).unwrap();
        }
        let task = json!({"id":"task","title":"Docs cleanup","brief":"docs","status":"done","order":1,"createdAt":0,"endedAt":5,"thread":"t"});
        hub.store.kv_set_json("work.a", &json!([task])).unwrap();
        let talk = conversation::handed(&hub, "a", "t", "task").unwrap();
        mirror(&hub, &talk.id, "t", "task:5", "report", "done", Access::Allow).unwrap();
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
}
