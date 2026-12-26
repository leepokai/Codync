//! What the host posts to a thread that isn't the user's: what came home of its talks, an answer to what it asked too
//! ([`conclude`]), and the user's choice on a card. A change to its task goes through `update`. What is passed on so is
//! marked ([`passed_on`]).

use super::later::{By, note};
use super::level as msg_level;
use super::tasks::{self, Status, Task};
use super::thread::{Refused, post_to};
use crate::agent::bot::Cmd;
use crate::chat::team::Hold;
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::Arc;

/// The field that marks what a thread reads of its records (`team::conclusion`): such words never stop its turn.
pub const CONCLUDED: &str = "concluded";

/// [`conclude`]'s refusal (its category) while the thread doesn't work: its task ended, or waits for a place. It reads
/// that when it works again.
pub const NOT_WORKING: &str = "not_working";

/// What a thread is given of a record of its (`team::conclusion`).
pub struct Concluded<'a> {
    /// Its entry's id: given once, however often it is handed over.
    pub id: &'a str,
    /// The line its transcript has.
    pub line: &'a str,
    /// What the agent hears.
    pub told: &'a str,
    /// The capsule it is, as that stood (its entry's `data`).
    pub capsule: &'a Value,
    /// What holds the turn that reads it, where it answers what the thread asked; free for all else of a record.
    pub hold: Hold,
    /// It is the words of another of this computer's bots or threads, whose own row holds that turn as it is then
    /// (`level::from_own`).
    pub own_row: bool,
}

/// `words` go to `thread` as words passed on, kept with its task, which it reads at its next step and which never stop
/// its turn. Refused while no task of its works: nothing takes one up for that. Refused too where the thread only waited
/// and has no place to go on in: its task is first in line, and it is given them then. Answers their entry.
pub fn conclude(hub: &Arc<Hub>, thread: &BotConfig, words: &Concluded<'_>) -> Result<String> {
    let Concluded { id, line, told, capsule, hold, own_row } = *words;
    if let Some(given) = hub.store.entry(id) {
        return Ok(given.id);
    }
    let owner = super::steer::config(hub, thread.owner())?;
    let steer = tasks::change(hub, thread.owner(), |tasks| {
        let on = tasks::of_thread(tasks, &thread.id).map(|task| task.id.clone());
        if on.is_some_and(|id| super::dispatch::back_in_line(hub, &owner, tasks, &id)) {
            return Ok(None);
        }
        let working = |task: &&mut Task| matches!(task.status, Status::Working | Status::NeedsYou);
        let task = tasks::of_thread_mut(tasks, &thread.id).filter(working);
        let task = task.ok_or_else(|| Refused::error(NOT_WORKING, "its task has ended".to_owned()))?;
        let mut data = passed_on(line);
        data[crate::chat::prompt::TOLD] = told.into();
        data[CONCLUDED] = true.into();
        data["conversation"] = capsule["conversation"].clone();
        data["conversation"]["brought"] = true.into();
        msg_level::stamp_hold(&mut data, hold);
        if own_row {
            data[msg_level::HERE] = true.into();
        }
        // Kept words have no level: a new session would read held ones freely.
        if !hold.access().is_ceiling() {
            note(task, By::Talk, line);
        }
        super::thread::post_once(hub, thread, id, data).map(Some)
    })?;
    let steer = steer.ok_or_else(|| Refused::error(NOT_WORKING, "its task waits for a place".to_owned()))?;
    // It has the words either way: unsteered, it reads them after its turn.
    if steer && let Err(error) = hub.send_cmd(&thread.id, Cmd::Steer { entry_id: id.to_owned() }) {
        tracing::info!(thread = %thread.id, error = format!("{error:#}"), "couldn't steer a thread to a record");
    }
    Ok(id.to_owned())
}

/// The user's choice on thread `thread`'s open `request_decision` card (`data`, their message) goes to it as its next
/// message, under its box's lock as words passed on do: its actor hands it to the turn that runs, or starts one when that
/// ended waiting for it (`agent::bot::answers`). Refused once its task ended.
pub fn tell_choice(hub: &Arc<Hub>, thread: &BotConfig, data: Value) -> Result<()> {
    tasks::change(hub, thread.owner(), |tasks| {
        let task = tasks::of_thread(tasks, &thread.id);
        anyhow::ensure!(task.is_some_and(|task| task.status == Status::Working), "its task has ended");
        post_to(hub, thread, data).map(drop)
    })
}

/// The task of `tasks` that works now on the thread of `task`, or waits to go on there, when `task` ended and that one
/// followed it.
pub(super) fn followed_by(tasks: &[Task], task: &Task) -> Option<String> {
    let thread = task.thread.as_deref().filter(|_| task.status.ended())?;
    let waits = |next: &&Task| next.waits_in_thread() && next.thread.as_deref() == Some(thread);
    tasks::of_thread(tasks, thread).or_else(|| tasks.iter().find(waits)).map(|next| next.id.clone())
}

/// How many of the last things said about its task ([`super::later`]) a message holds, where that isn't one.
pub(super) const KEPT: &str = "kept";

/// `text` as words passed on to a thread (`from: host`, `relay`), which its task keeps (`later`) unless they are held.
pub(super) fn passed_on(text: &str) -> Value {
    json!({"text": text, "from": "host", "relay": true})
}

/// Whether a transcript entry's `data` is words passed on.
pub fn is_passed_on(data: &Value) -> bool {
    data["relay"] == true
}

/// How many of the last things said about a task ([`super::later`]) the words passed on among `posted` (transcript
/// entries' `data`) are.
pub fn kept<'a>(posted: impl IntoIterator<Item = &'a Value>) -> usize {
    let is_kept = |data: &&Value| is_passed_on(data) && !msg_level::holds(data);
    let many = |data: &Value| data[KEPT].as_u64().and_then(|many| usize::try_from(many).ok()).unwrap_or(1);
    posted.into_iter().filter(is_kept).map(many).sum()
}

#[cfg(test)]
mod tests {
    use super::super::update::tests::boxed;
    use super::*;

    /// A press on a thread's card after its task ended reaches no thread: refused, so the card isn't marked answered.
    #[tokio::test]
    async fn a_choice_never_reaches_an_ended_task() {
        let tasks = json!([{"id": "i1", "title": "Docs", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
            "thread": "thread-1"}]);
        let hub = boxed(None, &["thread-1"], &tasks);
        let thread = hub.store.bot("thread-1").expect("read").expect("saved").config;
        let refused = tell_choice(&hub, &thread, json!({"text": "Staging"})).expect_err("ended");
        assert!(refused.to_string().contains("its task has ended"));
    }

    #[test]
    fn a_message_counts_as_many_kept_words_as_it_holds_and_a_held_one_none() {
        let mut two = passed_on("B, C");
        two[KEPT] = 2.into();
        let mut held = passed_on("D");
        msg_level::stamp_hold(&mut held, Hold::FREE.with_row(codync_network::Access::Ask));
        assert_eq!(kept(&[passed_on("A"), two, held, json!({"text": "Q"})]), 3);
    }
}
