//! The user renames one of their threads (`renameWork`, from the thread's ⋯ menu): the task's title changes, which its
//! row, its thread's header and what its bot reads of its box all show. A thread that ended a while ago comes back into
//! the box first, as a message to it does. A routine's run and another bot's request keep the title their owner gave.

use super::thread::{Refused, writable};
use super::{MAX_TITLE, archive, tasks};
use crate::hub::Hub;
use anyhow::Result;

/// Names `bot`'s task `id` `title`: one line, trimmed, at most [`MAX_TITLE`] characters.
pub fn rename(hub: &Hub, bot: &str, id: &str, title: &str) -> Result<()> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        return Err(Refused::error("empty", "a thread's name can't be empty".into()));
    }
    if title.chars().count() > MAX_TITLE {
        return Err(Refused::error("too_long", format!("a thread's name is at most {MAX_TITLE} characters")));
    }
    archive::bring_back_if(hub, bot, id, writable)?;
    tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        writable(task)?;
        task.title = title;
        Ok(())
    })?;
    hub.emit_bot(bot);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use serde_json::json;

    fn put(hub: &Hub, task: &serde_json::Value) {
        let task = serde_json::from_value(task.clone()).expect("a task");
        tasks::change(hub, "b1", |tasks| {
            tasks.push(task);
            Ok(())
        })
        .expect("saved");
    }

    fn title(hub: &Hub, id: &str) -> String {
        tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == id).expect("there").title
    }

    fn category(error: &anyhow::Error) -> &'static str {
        error.downcast_ref::<Refused>().expect("refused").category
    }

    #[test]
    fn a_thread_takes_its_new_name_on_one_line() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        put(&hub, &json!({"id": "t1", "title": "Fix it", "brief": "b", "status": "done", "order": 1, "createdAt": 1}));
        rename(&hub, "b1", "t1", "  Ship the\n login  fix ").expect("renamed");
        assert_eq!(title(&hub, "t1"), "Ship the login fix");
    }

    #[test]
    fn an_empty_or_long_name_or_someone_elses_thread_is_refused() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        put(&hub, &json!({"id": "t1", "title": "Fix it", "brief": "b", "status": "done", "order": 1, "createdAt": 1}));
        put(
            &hub,
            &json!({"id": "r1", "title": "Nightly", "brief": "b", "status": "done", "order": 1, "createdAt": 1,
            "source": {"kind": "routine", "id": "n", "run": "r"}}),
        );
        assert_eq!(category(&rename(&hub, "b1", "t1", " \n ").expect_err("empty")), "empty");
        assert_eq!(category(&rename(&hub, "b1", "t1", &"x".repeat(MAX_TITLE + 1)).expect_err("long")), "too_long");
        assert_eq!(category(&rename(&hub, "b1", "r1", "Mine").expect_err("a routine's")), "read_only");
        assert_eq!(title(&hub, "t1"), "Fix it");
        assert_eq!(title(&hub, "r1"), "Nightly");
    }

    #[test]
    fn a_refused_rename_leaves_an_archived_task_in_the_archive() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let ended = crate::store::now_ms() - 10 * 24 * 60 * 60 * 1000;
        put(
            &hub,
            &json!({"id": "r1", "title": "Nightly", "brief": "b", "status": "done", "order": 1, "createdAt": 1,
            "endedAt": ended, "source": {"kind": "routine", "id": "n", "run": "r"}}),
        );
        super::super::age(&hub, "b1");
        assert!(archive::task(&hub.store, "b1", "r1").is_some(), "archived");
        assert_eq!(category(&rename(&hub, "b1", "r1", "Mine").expect_err("a routine's")), "read_only");
        assert!(archive::task(&hub.store, "b1", "r1").is_some(), "still archived");
        assert!(tasks::load(&hub.store, "b1").is_empty(), "not back in the box");
    }
}
