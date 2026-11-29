//! The user switches the model a thread of theirs runs on (`setThreadModel`), as they switch a bot's in its chat: the
//! task's setup takes it, so a thread still waiting starts on it, and a thread already there is reconfigured, which
//! starts its agent again on that model (after a turn that runs) and keeps the conversation. Only that thread
//! changes: its bot's setup stays as it is.

use super::tasks::{self, Model};
use super::thread::writable;
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::hub::Hub;
use anyhow::{Result, ensure};

/// The longest model id or setting the host takes from a client.
const MAX_MODEL_TEXT: usize = 200;

/// Puts `bot`'s task `id` on `model`; its thread, if it has one, runs on it from now on.
pub fn set_model(hub: &Hub, bot: &str, id: &str, model: Model) -> Result<()> {
    let long = |text: &str| text.len() > MAX_MODEL_TEXT;
    ensure!(
        !model.id.as_deref().is_some_and(long)
            && !model.options.iter().any(|(k, v)| k.is_empty() || long(k) || long(v)),
        "a model's id and settings are short words"
    );
    let thread = tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        writable(task)?;
        task.setup.model = Some(model.clone());
        Ok(task.thread.clone())
    })?;
    if let Some(thread) = thread {
        // Saved and sent under one lock, as `fallbacks_changed` does, so a later change reaches the thread after this one.
        let _g = hub.emit_lock.locked();
        if let Some(mut cfg) = hub.store.bot(&thread)?.filter(|row| !row.deleted).map(|row| row.config) {
            cfg.model = model.id;
            cfg.model_options = model.options;
            hub.store.save_bot(&cfg)?;
            if hub.has_actor(&cfg.id) {
                let id = cfg.id.clone();
                hub.send_cmd(&id, Cmd::Reconfigure(Box::new(cfg)))?;
            }
        }
    }
    hub.emit_bot(bot);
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
        let long = Model { id: Some("x".repeat(MAX_MODEL_TEXT + 1)), options: BTreeMap::new() };
        assert!(set_model(&hub, "b1", "r1", long).is_err());
    }
}
