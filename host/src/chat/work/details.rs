//! `taskWords`: what a task is, as its details show it on every client: the brief it was handed out with, by whom and
//! when, and what was said about it since ([`later::wire`]). One that hasn't started has them too, and one in the
//! archive.

use super::tasks::{Source, Task};
use super::{archive, later, tasks};
use crate::analytics::{self, Event};
use crate::hub::Hub;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};

/// The words of `bot`'s task `id`. `opened`: its details have just been opened, not read again for something new.
pub fn words(hub: &Hub, bot: &str, id: &str, opened: bool) -> Result<Value> {
    let boxed = tasks::load(&hub.store, bot).into_iter().find(|task| task.id == id);
    let task = boxed.or_else(|| archive::task(&hub.store, bot, id)).ok_or_else(|| anyhow!("no such task"))?;
    let said = later::wire(&task);
    if opened {
        let properties = json!({"kind": task.kind.as_str(), "status": task.status, "later": said.len()});
        analytics::capture(hub, Event::TaskWordsShown, properties.as_object().cloned().unwrap_or_default());
    }
    let (by, name) = handed_out(&task);
    Ok(json!({
        "title": task.title, "by": by, "name": name, "at": task.created_at, "brief": task.brief,
        "usersWords": task.words, "later": said,
    }))
}

/// Who `task` is from: `by`, and an app's name.
fn handed_out(task: &Task) -> (&'static str, Option<&str>) {
    match (&task.started_by, &task.source) {
        (Some(app), _) => ("app", Some(&app.label)),
        (None, Source::Bot) => ("bot", None),
        (None, Source::User) => ("user", None),
        (None, Source::Routine { .. }) => ("routine", None),
    }
}

#[cfg(test)]
mod tests {
    use super::super::update::tests::boxed;
    use super::*;

    #[tokio::test]
    async fn a_tasks_words_are_its_brief_and_what_was_said_since_before_it_starts_too() {
        let hub = boxed(
            None,
            &[],
            &json!([
                {"id": "w", "title": "Docs", "brief": "Write them.", "status": "waiting", "order": 1, "createdAt": 5,
                    "words": "write docs", "later": [
                        {"by": {"kind": "bot"}, "at": 7, "text": "the API too"}, {"by": {"kind": "user"}, "text": "short"},
                        {"by": {"kind": "talk"}, "at": 8, "text": "an answer of a talk"}]},
                {"id": "a", "title": "Sync", "brief": "Sync it.", "status": "waiting", "order": 2, "createdAt": 6,
                    "source": {"kind": "user"}, "startedBy": {"client": "c", "label": "Linear", "level": "ask"}},
            ]),
        );
        let docs = words(&hub, "b1", "w", true).expect("its words");
        assert_eq!((&docs["by"], &docs["at"], &docs["brief"]), (&json!("bot"), &json!(5), &json!("Write them.")));
        assert_eq!(docs["usersWords"], "write docs");
        let said = [
            json!({"by": "bot", "name": null, "at": 7, "text": "the API too"}),
            json!({"by": "user", "name": null, "at": null, "text": "short"}),
        ];
        assert_eq!(docs["later"], json!(said), "a talk's answer is the talk's, on its page");
        let sync = words(&hub, "b1", "a", false).expect("its words");
        assert_eq!((&sync["by"], &sync["name"]), (&json!("app"), &json!("Linear")));
        assert!(words(&hub, "b1", "gone", true).is_err());
        assert_eq!(hub.analytics.take_events().iter().filter(|e| e["event"] == "task_words_shown").count(), 1);
    }
}
