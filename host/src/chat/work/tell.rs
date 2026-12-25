//! What the host posts to a thread that isn't the user's: an answer to what the thread asked (`ask_chat`,
//! `thread_reply`), what came home of its talks ([`conclude`]), and the user's choice on a card. A change to its task goes
//! through `update`. What is posted for its bot is marked as such ([`Passed`]).

use super::later::{By, note, note_waiting};
use super::level as msg_level;
use super::tasks::{self, Status, Task};
use super::thread::{Refused, bots_own, post_to, reopen, thread_of};
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::team::{Hold, conversation};
use crate::hub::Hub;
use crate::store::rounds::Question;
use crate::store::{BotConfig, Entry};
use anyhow::{Result, anyhow};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// Where an answer went ([`tell_closing`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Told {
    /// With the waiting task, for its thread to read when it starts.
    Waiting,
    /// A message in the working task's thread.
    Working,
    /// The task had ended: its thread works on it again, in the session it kept, from these words.
    Reopened,
}

/// What [`tell_closing`] does with a task that ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ended {
    /// A done or failed task's thread goes on in its session, this far into the answer's chain.
    Reopen(u8),
    /// It is refused: the answer came too late for it (to a thread's `ask_chat`).
    Refuse,
}

/// What [`tell_closing`] brings a thread.
pub(super) struct Words<'a> {
    pub text: &'a str,
    pub passed: Passed,
    pub ended: Ended,
    /// What holds the turn that handles them: for another bot's answer this computer's own row too.
    pub hold: Hold,
    /// The message in a conversation they answer, whose capsule the thread shows for them. None for the host's own.
    pub answers: Option<&'a Question>,
}

/// Brings the thread of `bot`'s task `id` the answer it waits for (`words`), at its next step, or as a turn of its own.
/// `close` ends that wait under the box's lock, just before the answer is posted there. Before it, so the turn the answer
/// starts doesn't find the wait still open; under one lock with it, so a turn that ends meanwhile (`work::finished`, which
/// takes that lock) finds the answer waiting and never ends the task without it. Where `close` fails, nothing is brought.
pub(super) fn tell_closing(
    hub: &Arc<Hub>,
    bot: &str,
    id: &str,
    words: &Words,
    close: impl FnOnce() -> Result<()>,
) -> Result<Told> {
    let Words { text, ended, hold, .. } = *words;
    let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    if let Ended::Reopen(_) = ended {
        out_of_archive(hub, &owner, id)?;
    }
    let (told, steer) = tasks::change(hub, bot, |tasks| {
        close()?;
        let id = goes_to(tasks, id, ended)?;
        let task = tasks::find(tasks, &id)?;
        match task.status {
            // It would keep the words without their level, and read them freely when it starts.
            Status::Waiting if hold.access().is_ceiling() => {
                let why = format!("\"{}\" isn't working: it can't take words held to a level", task.title);
                Err(Refused::error("held", why))
            }
            Status::Waiting => {
                note_waiting(task, By::Talk, text);
                Ok((Told::Waiting, None))
            }
            // A task waiting on the user (never saved so) works all the same.
            Status::Working | Status::NeedsYou => {
                let thread = thread_of(&hub.store, task)?;
                let (entry, queued) = bring(hub, task, &thread, words)?;
                Ok((Told::Working, queued.then_some((thread.id, entry.id))))
            }
            Status::Stopped => Err(stopped(task)),
            Status::Done | Status::Failed => {
                let Ended::Reopen(hops) = ended else {
                    return Err(Refused::error("ended", format!("\"{}\" has ended", task.title)));
                };
                go_on_with(hub, &owner, tasks, &id, words, hops)?;
                Ok((Told::Reopened, None))
            }
        }
    })?;
    if let Some((thread, entry_id)) = steer {
        hub.send_cmd(&thread, Cmd::Steer { entry_id })?;
    }
    if told == Told::Reopened {
        // It shows under Threads again, and what follows the bot from outside its chat counts it working.
        super::dispatch(hub, bot);
    }
    Ok(told)
}

/// The field that marks what a thread reads of its records (`team::conclusion`): such words never stop its turn.
pub const CONCLUDED: &str = "concluded";

/// [`conclude`]'s refusal (its category) when the thread's task ended: it reads that when it works again.
pub const TASK_ENDED: &str = "ended";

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
}

/// `words` go to `thread` as words passed on, kept with its task, which it reads at its next step and which never stop
/// its turn. Refused while no task of its works: nothing takes one up for that. Answers their entry.
pub fn conclude(hub: &Arc<Hub>, thread: &BotConfig, words: &Concluded<'_>) -> Result<String> {
    let Concluded { id, line, told, capsule } = *words;
    if let Some(given) = hub.store.entry(id) {
        return Ok(given.id);
    }
    let steer = tasks::change(hub, thread.owner(), |tasks| {
        let working = |task: &&mut Task| matches!(task.status, Status::Working | Status::NeedsYou);
        let task = tasks::of_thread_mut(tasks, &thread.id).filter(working);
        let task = task.ok_or_else(|| Refused::error(TASK_ENDED, "its task has ended".to_owned()))?;
        let mut data = Passed::Told.data(line);
        data[crate::chat::prompt::TOLD] = told.into();
        data[CONCLUDED] = true.into();
        data["conversation"] = capsule["conversation"].clone();
        data["conversation"]["brought"] = true.into();
        note(task, By::Talk, line);
        super::thread::post_once(hub, thread, id, data)
    })?;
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

/// A task that ended over a week ago is in the archive: it comes back to the box only once it may go on there. One whose
/// thread works on a task that followed it now isn't needed: that one is told.
fn out_of_archive(hub: &Hub, owner: &BotConfig, id: &str) -> Result<()> {
    let Some(archived) = super::archive::task(&hub.store, &owner.id, id) else { return Ok(()) };
    may_go_on(&archived)?;
    seat_free(hub, owner, &tasks::load(&hub.store, &owner.id), archived.source.seated())?;
    super::archive::bring_back(hub, &owner.id, id)
}

/// Whether ended `task` may go on: work that wasn't stopped, and isn't the user's own.
fn may_go_on(task: &Task) -> Result<()> {
    bots_own(task)?;
    if task.status == Status::Stopped {
        return Err(stopped(task));
    }
    Ok(())
}

/// Whether `owner` (`tasks`: its box) has a seat under its ceiling for `seated` work that goes on at once.
fn seat_free(hub: &Hub, owner: &BotConfig, tasks: &[Task], seated: bool) -> Result<()> {
    if seated && super::dispatch::free_seats(hub, owner, tasks) == 0 {
        return Err(Refused::error("full", "every thread of its bot is busy".to_owned()));
    }
    Ok(())
}

/// The task of the box `tasks` an answer to its task `id` goes to: with [`Ended::Reopen`], the one that followed it on its
/// thread when it ended, else `id` itself.
fn goes_to(tasks: &[Task], id: &str, ended: Ended) -> Result<String> {
    let task = tasks.iter().find(|i| i.id == id).ok_or_else(|| anyhow!("no such task"))?;
    let next = matches!(ended, Ended::Reopen(_)).then(|| followed_by(tasks, task)).flatten();
    Ok(next.unwrap_or_else(|| id.to_owned()))
}

/// The task of `tasks` that works now on the thread of `task`, or waits to go on there, when `task` ended and that one
/// followed it.
pub(super) fn followed_by(tasks: &[Task], task: &Task) -> Option<String> {
    let thread = task.thread.as_deref().filter(|_| task.status.ended())?;
    let waits = |next: &&Task| next.waits_in_thread() && next.thread.as_deref() == Some(thread);
    tasks::of_thread(tasks, thread).or_else(|| tasks.iter().find(waits)).map(|next| next.id.clone())
}

fn stopped(task: &Task) -> anyhow::Error {
    Refused::error("stopped", format!("\"{}\" was stopped", task.title))
}

/// How many of the last things said about its task ([`super::later`]) a message holds, where that isn't one.
pub(super) const KEPT: &str = "kept";

/// What the host posts to a thread for its bot, as its transcript marks it: `from: host` and `relay`; `botReply` for
/// another bot's answer to a routine run's `send_message` (`super::thread_reply`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Passed {
    /// Words passed on, which the task keeps (`later`).
    Told,
    /// Another bot's answer to the thread's `send_message` request (`super::thread_reply`), never kept. `here`: one of
    /// this computer's own bots answered, so its own access row holds the turn that reads it (`level::from_own`).
    Replied { here: bool },
}

impl Passed {
    /// `text` posted so.
    pub(super) fn data(self, text: &str) -> Value {
        match self {
            Self::Told => json!({"text": text, "from": "host", "relay": true}),
            Self::Replied { here: false } => json!({"text": text, "from": "host", "botReply": true}),
            Self::Replied { here: true } => json!({"text": text, "from": "host", "botReply": true, "here": true}),
        }
    }

    /// Whose words they are, for analytics (`answer_unlinked`'s `from`).
    fn giver(self) -> &'static str {
        match self {
            Self::Told => "chat",
            Self::Replied { here: true } => "here",
            Self::Replied { here: false } => "elsewhere",
        }
    }

    /// How many of the last things said about a task ([`super::later`]) the words passed on among `posted` (transcript
    /// entries' `data`) are.
    pub fn kept<'a>(posted: impl IntoIterator<Item = &'a Value>) -> usize {
        let is_kept = |data: &&Value| Self::of(data) == Some(Self::Told) && !msg_level::of(data).is_ceiling();
        let many = |data: &Value| data[KEPT].as_u64().and_then(|many| usize::try_from(many).ok()).unwrap_or(1);
        posted.into_iter().filter(is_kept).map(many).sum()
    }

    /// What a transcript entry's `data` the bot's chat posted is, if it posted it.
    pub fn of(data: &Value) -> Option<Self> {
        if data["botReply"] == true {
            return Some(Self::Replied { here: data["here"] == true });
        }
        (data["relay"] == true).then_some(Self::Told)
    }
}

/// Posts `words` to `task`'s `thread`, as the capsule of the conversation they are in. Words passed on are kept with the
/// task. Answers the posted entry and whether it waits behind a running turn.
fn bring(hub: &Arc<Hub>, task: &mut Task, thread: &BotConfig, words: &Words) -> Result<(Entry, bool)> {
    let Words { text, passed, hold, answers, .. } = *words;
    let mut data = passed.data(text);
    msg_level::stamp_hold(&mut data, hold);
    // Kept words have no level: a new session would read held ones freely.
    if passed == Passed::Told && !hold.access().is_ceiling() {
        note(task, By::Talk, text);
    }
    let shown = answers.filter(|question| conversation::link_answer(hub, &thread.id, question, &mut data));
    // Their page was deleted meanwhile: a word of its bot's opens it again.
    if answers.is_some() && shown.is_none() && passed == Passed::Told {
        super::exchange::from_bot(hub, thread, task, &mut data)?;
    }
    if answers.is_some() && data.get("conversation").is_none() {
        analytics::capture(hub, Event::AnswerUnlinked, Map::from_iter([("from".to_owned(), passed.giver().into())]));
    }
    let posted = post_to(hub, thread, data)?;
    if let Some(question) = shown {
        conversation::answer_posted(hub, &thread.id, question, &posted.0.id);
    }
    Ok(posted)
}

/// Another bot's answer has `owner`'s ended task `id` go on with it (`words`) in the session it kept, `hops` into that
/// chain: at once or, with every seat taken, not at all.
fn go_on_with(hub: &Arc<Hub>, owner: &BotConfig, tasks: &mut [Task], id: &str, words: &Words, hops: u8) -> Result<()> {
    let task = tasks::find(tasks, id)?;
    let mut thread = thread_of(&hub.store, task)?;
    let seated = task.source.seated();
    seat_free(hub, owner, tasks, seated)?;
    let task = tasks::find(tasks, id)?;
    reopen(hub, owner, task, &mut thread)?;
    task.hops = hops;
    task.asked_from.clear();
    hub.work.answering(&thread.id, hops);
    bring(hub, task, &thread, words).map(drop)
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
    fn a_message_counts_as_many_kept_words_as_it_holds_and_an_answer_none() {
        let mut two = Passed::Told.data("B, C");
        two[KEPT] = 2.into();
        let posted = [Passed::Told.data("A"), two, Passed::Replied { here: false }.data("Q")];
        assert_eq!(Passed::kept(&posted), 3);
    }
}
