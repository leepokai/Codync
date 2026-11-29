//! The user switches the model a thread of theirs runs on (`setThreadModel`), as they switch a bot's in its chat: the
//! task's setup takes it, so a thread still waiting starts on it, and a thread already there is reconfigured, which
//! starts its agent again on that model (after a turn that runs) and keeps the conversation. Only that thread
//! changes: its bot's setup stays as it is. A thread on a fallback agent keeps that step's model, and its row names
//! no model to switch until it is back on its own.

use super::archive;
use super::tasks::{self, Model};
use super::thread::{Refused, writable};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::hub::Hub;
use anyhow::Result;

/// Puts `bot`'s task `id` on `model`; its thread, if it has one, runs on it from now on.
pub fn set_model(hub: &Hub, bot: &str, id: &str, model: Model) -> Result<()> {
    model.check()?;
    // A thread that ended a while ago comes back into the box first, as a message to it does.
    archive::bring_back(hub, bot, id)?;
    // Under the box's lock, which a thread starts under from its row as saved then (`dispatch::begin`): the switch
    // reaches either that row or the actor it started.
    tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        writable(task)?;
        if let Some(thread) = task.thread.as_deref() {
            switch(hub, thread, &model, &task.title)?;
        }
        task.setup.model = Some(model);
        Ok(())
    })?;
    hub.emit_bot(bot);
    Ok(())
}

/// Puts the thread bot `thread` of the task `title` on `model`, and its actor while it runs. Refused while the thread
/// is on a fallback: that step's agent keeps its own model.
fn switch(hub: &Hub, thread: &str, model: &Model, title: &str) -> Result<()> {
    // Saved and sent under one lock, as `fallbacks_changed` does, so a later change reaches the thread after this one.
    let _g = hub.emit_lock.locked();
    let Some(mut cfg) = hub.store.bot(thread)?.filter(|row| !row.deleted).map(|row| row.config) else { return Ok(()) };
    if tasks::runs(&hub.store, &cfg).1.is_none() {
        let why = format!("\"{title}\" runs on a fallback agent now, which keeps its own model");
        return Err(Refused::error("on_fallback", why));
    }
    cfg.model.clone_from(&model.id);
    cfg.model_options.clone_from(&model.options);
    hub.store.save_bot(&cfg)?;
    if hub.has_actor(&cfg.id) {
        let id = cfg.id.clone();
        hub.send_cmd(&id, Cmd::Reconfigure { base: Box::new(cfg), pause_generation: None })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::BotConfig;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    fn put(hub: &Hub, task: &Value) {
        let task = serde_json::from_value(task.clone()).expect("a task");
        tasks::change(hub, "b1", |tasks| {
            tasks.push(task);
            Ok(())
        })
        .expect("saved");
    }

    fn sonnet() -> Model {
        Model { id: Some("sonnet".into()), options: BTreeMap::from([("effort".into(), "high".into())]) }
    }

    #[test]
    fn a_threads_model_is_its_own_and_its_bots_stays() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        put(
            &hub,
            &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "source": {"kind": "user"}}),
        );
        put(
            &hub,
            &json!({"id": "i2", "title": "Later", "brief": "x", "status": "waiting", "order": 2, "createdAt": 0,
            "source": {"kind": "user"}}),
        );

        set_model(&hub, "b1", "i1", sonnet()).expect("switched");
        set_model(&hub, "b1", "i2", sonnet()).expect("switched before it started");

        let saved = hub.store.bot("thread-1").expect("read").expect("there").config;
        assert_eq!(
            (saved.model.as_deref(), saved.model_options.get("effort").map(String::as_str)),
            (Some("sonnet"), Some("high"))
        );
        assert_eq!(hub.store.bot("b1").expect("read").expect("there").config.model.as_deref(), Some("opus"));
        let rows = tasks::wire(&hub, &hub.store.bot("b1").expect("read").expect("there").config);
        let model = |at: usize| (rows[at]["model"]["id"].as_str(), rows[at]["model"]["options"]["effort"].as_str());
        assert_eq!(model(0), (Some("sonnet"), Some("high")), "its row shows the thread's model");
        assert_eq!(model(1), (Some("sonnet"), Some("high")), "a thread still waiting will start on it");
    }

    #[tokio::test]
    async fn a_running_thread_is_reconfigured_and_one_on_a_fallback_keeps_its_model() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig {
            thread_of: Some("b1".into()),
            fallbacks: vec![crate::store::Fallback { backend: "codex".into(), ..Default::default() }],
            ..bot("thread-1", "Mika", "/tmp")
        };
        hub.store.save_bot(&thread).expect("saved");
        put(
            &hub,
            &json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1", "source": {"kind": "user"}}),
        );
        let mut actor = hub.attach_bot_for_test("thread-1");

        set_model(&hub, "b1", "i1", sonnet()).expect("switched");
        let Ok(Cmd::Reconfigure { base: cfg, .. }) = actor.try_recv() else {
            panic!("the running thread is reconfigured")
        };
        assert_eq!(
            (cfg.model.as_deref(), cfg.model_options.get("effort").map(String::as_str)),
            (Some("sonnet"), Some("high"))
        );

        hub.store.kv_set("fallback.on.thread-1", &crate::agent::fallback::login(&thread, 1)).expect("saved");
        let other = Model { id: Some("haiku".into()), options: BTreeMap::new() };
        let refused = set_model(&hub, "b1", "i1", other).expect_err("on a fallback");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("on_fallback"));
        assert!(actor.try_recv().is_err(), "nothing sent");
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "i1").expect("there");
        assert_eq!(task.setup.model, Some(sonnet()), "its task keeps the model it had");
    }

    #[test]
    fn another_bots_request_and_an_unknown_task_keep_their_model() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        put(
            &hub,
            &json!({"id": "r1", "title": "Asked", "brief": "x", "status": "waiting", "order": 1, "createdAt": 0,
            "source": {"kind": "request"}}),
        );
        assert!(set_model(&hub, "b1", "r1", sonnet()).is_err(), "another bot's request is read only");
        assert!(set_model(&hub, "b1", "nope", sonnet()).is_err());
        let long = Model { id: Some("x".repeat(tasks::MAX_MODEL_TEXT + 1)), options: BTreeMap::new() };
        assert!(set_model(&hub, "b1", "r1", long).is_err());
    }
}
