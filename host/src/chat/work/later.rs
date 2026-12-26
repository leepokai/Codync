//! What was said about a task after it was handed out (`Task::later`): one list, oldest first, that says who said it
//! and when. A session that starts the task, or picks it up, is told all of it; every client shows it in the task's
//! details ([`wire`]).

use super::external::StartedBy;
use super::tasks::Task;
use crate::prompt::{Element, Tag, When};
use crate::store::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// On the message an app's words were given in: the agent spoke in the turn that has it.
pub(super) const READ: &str = "readByAgent";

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
    /// The app that said it, at the level it said it at: a thread is given it at no more, however often its work starts
    /// again ([`held_at`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<StartedBy>,
    /// The message its thread was given it in, whose own turn reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

/// `by` said `words` about `task`. The user's last words said again (their turn was retried) are kept once; anyone
/// else says something again on purpose.
pub(super) fn note(task: &mut Task, by: By, words: &str) {
    let words = words.trim();
    let again = by == By::User && last_of_user(task).is_some_and(|last| last.text == words);
    if !words.is_empty() && !again {
        task.later.push(Later {
            by,
            at: Some(now_ms()),
            text: words.to_owned(),
            waits: false,
            held: None,
            entry: None,
        });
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

/// [`note`] for what app `by` said in the message `entry` of its thread, at the level it came at.
pub(super) fn note_sent(task: &mut Task, by: &StartedBy, words: &str, entry: &str) {
    let had = task.later.len();
    note(task, By::App { label: by.label.clone() }, words);
    for later in &mut task.later[had..] {
        (later.held, later.entry) = (Some(by.clone()), Some(entry.to_owned()));
    }
}

/// The app whose `words` go to its thread as one message, at the strictest level any of them came at.
pub(super) fn held_at(words: &[&Later]) -> Option<StartedBy> {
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

/// What `task`'s thread is still to be given.
pub(super) fn waiting(task: &Task) -> Vec<&Later> {
    task.later.iter().filter(|later| later.waits).collect()
}

/// What was said in the messages `gone`, which the user took out of `task`'s thread, goes: no new session is told it, and
/// no new thread is given it.
pub(super) fn taken_out(task: &mut Task, gone: impl Fn(&str) -> bool) {
    task.later.retain(|later| !later.entry.as_deref().is_some_and(&gone));
}

/// `task`'s thread has what waited for it, in the message `entry`.
pub(super) fn given(task: &mut Task, entry: &str) {
    for later in task.later.iter_mut().filter(|later| later.waits) {
        (later.waits, later.entry) = (false, Some(entry.to_owned()));
    }
}

/// What waited for `task`'s thread was stopped with it: nothing gives it any more.
pub(super) fn drop_waiting(task: &mut Task) {
    task.later.iter_mut().for_each(|later| later.waits = false);
}

/// `task` starts again in a new thread. Its first prompt has all that was said, but for a thread that opens with its
/// first message alone: that one is given again what its app or its bot said, behind it.
pub(super) fn start_again(task: &mut Task) {
    let alone = task.source.is_user();
    for later in &mut task.later {
        later.waits = alone && matches!(later.by, By::App { .. } | By::Bot);
        later.entry = None;
    }
}

/// `task` with only what a new session may be told ahead of the messages `now`: what those say, or what comes in a
/// message of its own, is left to that. An app's words are told only once a turn of their own, held at their level, read
/// them ([`READ`]): a message is sent before its turn has an agent. `data`: that of a message.
pub(super) fn heard_before(mut task: Task, now: &[String], data: impl Fn(&str) -> Option<Value>) -> Task {
    task.later.retain(|later| {
        let data = later.entry.as_deref().and_then(&data).unwrap_or_default();
        let read = match later.by {
            By::App { .. } => data["status"] == "sent" && data[READ] == true,
            _ => !later.waits && data["status"] != "queued",
        };
        read && later.entry.as_ref().is_none_or(|entry| !now.contains(entry))
    });
    task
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
        assert_eq!(waiting(&task), Vec::<&Later>::new(), "its first prompt has all of it");
        task.thread = Some("t".into());
        note_waiting(&mut task, By::Bot, "one");
        note_waiting(&mut task, By::Bot, "two");
        assert_eq!(waiting(&task).iter().map(|later| later.text.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        given(&mut task, "e1");
        assert_eq!(waiting(&task), Vec::<&Later>::new());
    }
}
