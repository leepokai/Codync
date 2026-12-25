//! What was said about a task after it was handed out (`Task::later`): one list, oldest first, that says who said it
//! and when. A session that starts the task, or picks it up, is told all of it; every client shows it in the task's
//! details ([`wire`]).

use super::external::StartedBy;
use super::tasks::Task;
use crate::prompt::{Element, Tag, When};
use crate::store::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Who said it. A bot's fork speaks for its bot.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum By {
    User,
    /// Its bot, by `update_task`.
    Bot,
    /// The outside app that started it.
    App {
        label: String,
    },
    /// What its thread was brought from a talk it is in: the thread's to know, not a word about the task.
    Talk,
}

/// One thing said about a task.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Later {
    pub by: By,
    /// When (ms). None for what a host kept before it kept that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    pub text: String,
    /// Its thread is still to be given it, as a message ([`waiting`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
    /// The app that said it while no thread was there, at the level it said it at: its thread is given it at no more
    /// ([`held_at`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<StartedBy>,
}

/// `by` said `words` about `task`. The user's last words said again (their turn was retried) are kept once; anyone
/// else says something again on purpose.
pub(super) fn note(task: &mut Task, by: By, words: &str) {
    let words = words.trim();
    let again = by == By::User && last_of_user(task).is_some_and(|last| last.text == words);
    if !words.is_empty() && !again {
        task.later.push(Later { by, at: Some(now_ms()), text: words.to_owned(), waits: false, held: None });
    }
}

/// [`note`] for a task that waits: the thread that has it is given the words as it takes the work up, and one that opens
/// with its first message alone, behind that. Any other new thread's first prompt has all that was said.
pub(super) fn note_waiting(task: &mut Task, by: By, words: &str) {
    let had = task.later.len();
    note(task, by, words);
    let waits = task.thread.is_some() || task.source.is_user();
    task.later[had..].iter_mut().for_each(|later| later.waits = waits);
}

/// [`note_waiting`] for the words of app `by`, which keep the level they came at.
pub(super) fn note_waiting_of(task: &mut Task, by: &StartedBy, words: &str) {
    let had = task.later.len();
    note_waiting(task, By::App { label: by.label.clone() }, words);
    task.later[had..].iter_mut().for_each(|later| later.held = Some(by.clone()));
}

/// The app whose `words` go to its thread as one message, at the strictest level any of them came at.
pub(super) fn held_at(words: &[Later]) -> Option<StartedBy> {
    words.iter().filter_map(|later| later.held.clone()).reduce(|held, next| StartedBy {
        level: held.level.min(next.level),
        limit: [held.limit, next.limit].into_iter().flatten().min(),
        ..held
    })
}

fn last_of_user(task: &Task) -> Option<&Later> {
    task.later.iter().rfind(|later| later.by == By::User)
}

/// The user's last words were `words`: they go, for their turn hears them again.
pub(super) fn take_back(task: &mut Task, words: &str) {
    if last_of_user(task).is_some_and(|last| last.text == words)
        && let Some(at) = task.later.iter().rposition(|later| later.by == By::User)
    {
        task.later.remove(at);
    }
}

/// What `task`'s thread is still to be given, which it has from here on.
pub(super) fn waiting(task: &mut Task) -> Vec<Later> {
    let waits = task.later.iter_mut().filter(|later| later.waits);
    waits.map(|later| Later { waits: std::mem::take(&mut later.waits), ..later.clone() }).collect()
}

/// `later` as a new session of the thread hears it, a tag each: the user's own words, what its chat or a talk of its
/// passed on, an app's as that app's.
pub(super) fn told<'a>(later: impl IntoIterator<Item = &'a Later>) -> Vec<String> {
    let tag = |later: &Later| match &later.by {
        By::User => Element::new(Tag::UserWords).attr("when", When::Since),
        By::Bot | By::Talk => Element::new(Tag::PassedOn),
        By::App { label } => super::external::element(label),
    };
    later.into_iter().map(|later| tag(later).data(&later.text).to_string()).collect()
}

/// What of `task` a new session is told ahead of a message: all but the last `with_it` things said by someone other than
/// the user, which are that message.
pub(super) fn before(task: &Task, with_it: usize) -> Vec<&Later> {
    let mut left = with_it;
    let mut said: Vec<&Later> = task.later.iter().rev().collect();
    said.retain(|later| {
        let in_message = later.by != By::User && left > 0;
        left -= usize::from(in_message);
        !in_message
    });
    said.reverse();
    said
}

/// How many things [`wire`] shows.
pub(super) fn count(task: &Task) -> usize {
    task.later.iter().filter(|later| later.by != By::Talk).count()
}

/// What was said about `task` since, as its details show it: who (`by`, an app's `name`), when and the words.
pub(super) fn wire(task: &Task) -> Vec<Value> {
    let row = |later: &Later| {
        let (by, name) = match &later.by {
            By::User => ("user", None),
            By::Bot => ("bot", None),
            By::App { label } => ("app", Some(label)),
            By::Talk => return None,
        };
        Some(json!({"by": by, "name": name, "at": later.at, "text": later.text}))
    };
    task.later.iter().filter_map(row).collect()
}

/// The texts of what `by` said about `task`.
#[cfg(test)]
pub(super) fn by(task: &Task, by: &By) -> Vec<String> {
    task.later.iter().filter(|later| later.by == *by).map(|later| later.text.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_is_one_list_in_order_and_a_retried_turn_is_kept_once() {
        let mut task = Task::waiting("Docs", "x", None, None, 0);
        note(&mut task, By::User, " skip the API ");
        note(&mut task, By::Bot, "and the guide");
        note(&mut task, By::User, "skip the API");
        note(&mut task, By::Bot, "and the guide");
        note(&mut task, By::App { label: "Linear".into() }, "ship it");
        note(&mut task, By::Talk, "the desk says yes");
        note(&mut task, By::Bot, "  ");
        let shown = wire(&task);
        let read = |row: &Value| (row["by"].as_str().map(str::to_owned), row["text"].as_str().map(str::to_owned));
        let expected =
            [("user", "skip the API"), ("bot", "and the guide"), ("bot", "and the guide"), ("app", "ship it")];
        let expected = expected.map(|(by, text)| (Some(by.to_owned()), Some(text.to_owned())));
        assert_eq!(shown.iter().map(read).collect::<Vec<_>>(), expected);
        assert!(shown.iter().all(|row| row["at"].is_i64()));
        assert_eq!(shown[3]["name"], "Linear");

        let told = told(before(&task, 1)).join("\n");
        assert!(!told.contains("the desk says yes") && told.contains("ship it"), "{told}");
        take_back(&mut task, "skip the API");
        assert_eq!(by(&task, &By::User), Vec::<String>::new());
    }

    #[test]
    fn a_thread_is_given_what_waits_for_it_once() {
        let mut task = Task::waiting("Docs", "x", None, None, 0);
        note_waiting(&mut task, By::Bot, "before it starts");
        assert!(waiting(&mut task).is_empty(), "its first prompt has all of it");
        task.thread = Some("t".into());
        note_waiting(&mut task, By::Bot, "one");
        note_waiting(&mut task, By::Bot, "two");
        assert_eq!(waiting(&mut task).iter().map(|later| later.text.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        assert_eq!(waiting(&mut task), Vec::new());
    }
}
