//! The bot talking to a thread: words passed on (`tell_thread`, and the answer to its `ask_chat`) that a waiting
//! task's thread reads when it starts, a working one gets as a message from the chat, and an ended one goes on with
//! in the session that did the work. What the chat posts to a thread is marked as its own ([`Passed`]).

use super::level as msg_level;
use super::tasks::{self, Kind, Status, Task};
use super::thread::{Refused, bots_own, note, post_to, reopen, thread_of};
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::group::chats;
use crate::chat::team::{Hold, conversation};
use crate::hub::Hub;
use crate::store::rounds::Question;
use crate::store::{BotConfig, Entry};
use anyhow::{Result, anyhow};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// Where words passed on to a thread went (`tell`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Told {
    /// With the waiting task, for its thread to read when it starts.
    Waiting,
    /// A message in the working task's thread; `queued`: it waits behind a running turn.
    Working { queued: bool },
    /// The task (of `kind`) had ended: its thread works on it again, in the session it kept, from these words.
    Reopened { kind: Kind },
}

impl Told {
    /// The task's status once told.
    pub fn status(self) -> Status {
        if self == Self::Waiting { Status::Waiting } else { Status::Working }
    }

    /// Where the words went, for analytics (`work_told`'s `to`).
    pub fn to(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Working { .. } => "working",
            Self::Reopened { .. } => "reopened",
        }
    }
}

/// What [`tell`] does with a task that ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ended<'a> {
    /// A done or failed task's thread goes on in its session.
    Reopen(Reopens<'a>),
    /// It is refused: the words came too late for it (the late answer to a thread's `ask_chat`).
    Refuse,
}

/// Who has an ended task go on: its work goes on in their chain, however far its own went before.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reopens<'a> {
    /// The running turn of this chat of the bot's (`tell_thread`): one hop further, which the bot's brakes may refuse.
    Turn(&'a str),
    /// Another bot's answer, this far into its chain.
    Answer(u8),
}

impl<'a> Ended<'a> {
    fn reopens(self) -> Option<Reopens<'a>> {
        match self {
            Self::Reopen(by) => Some(by),
            Self::Refuse => None,
        }
    }
}

/// The bot passes `words` on to the thread of its task `id` (`tell_thread`), and the task keeps them
/// (`Task::relayed`) so a session that starts the task, or starts it again, reads them. A working task also gets them as
/// a message in its thread from the chat (`from: host`, `relay`; every client quotes it there, as what the thread was
/// told), which waits behind a running turn as the user's does and keeps the task going until it is taken. `now`
/// hands it to that turn at its next step, or stops the turn for it where the agent takes no message mid-turn
/// (`agent::bot::steer`). A done or failed task, with [`Ended::Reopen`], is reopened as the user's message reopens it:
/// its thread goes on in the session that did the work, and reports again; a thread now on a task that followed it
/// is told there instead, which is the same session.
pub(super) fn tell(hub: &Arc<Hub>, bot: &str, id: &str, words: &Words) -> Result<Told> {
    tell_closing(hub, bot, id, words, || Ok(()))
}

/// What [`tell`] passes on, and how.
pub(super) struct Words<'a> {
    pub text: &'a str,
    pub now: bool,
    pub passed: Passed,
    pub ended: Ended<'a>,
    /// What holds the turn that handles them: what the turn passing them on carried, and for another bot's answer this
    /// computer's own row.
    pub hold: Hold,
    /// The question the turn passing them on answers: work they reopen in the conversation it was handed out in is for
    /// it now.
    pub question: Option<&'a str>,
    /// The message in a conversation they answer, whose capsule the thread shows for them: they are written there too.
    /// None for words nobody wrote there (the host's own, say).
    pub answers: Option<&'a Question>,
}

/// [`tell`] with an answer the thread waits for: `close` ends that wait under the box's lock, just before the answer is
/// posted there. Before it, so the turn the answer starts doesn't find the wait still open; under one lock with it, so a
/// turn that ends meanwhile (`work::finished`, which takes that lock) finds the answer waiting and never ends the task
/// without it. Where `close` fails, nothing is passed on.
pub(super) fn tell_closing(
    hub: &Arc<Hub>,
    bot: &str,
    id: &str,
    words: &Words,
    close: impl FnOnce() -> Result<()>,
) -> Result<Told> {
    let Words { text, now, passed, ended, hold, .. } = *words;
    let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    let words_id = id;
    let reopens = ended.reopens();
    let id = match reopens {
        Some(by) => out_of_archive(hub, &owner, id, by)?,
        None => id.to_owned(),
    };
    let (told, steer) = tasks::change(hub, bot, |tasks| {
        close()?;
        let id = goes_to(tasks, &id, ended)?;
        let task = tasks::find(tasks, &id)?;
        if passed == Passed::Told && !task.status.ended() && task.reply_to == tasks::ReplyTo::Thread {
            anyhow::bail!("the user is talking to this thread directly");
        }
        let delegates = passed == Passed::Told && reopens.is_some();
        if delegates && task.id == words_id && !task.status.ended() {
            anyhow::bail!("task is already active");
        }
        // A fresh delegation expects a report, unlike a reply to send_message.
        if delegates {
            task.reply_to = tasks::ReplyTo::Source;
        }
        match task.status {
            // It would keep the words without their level, and read them freely when it starts.
            Status::Waiting if hold.access().is_ceiling() => {
                let why = format!("\"{}\" isn't working: it can't take words held to a level", task.title);
                Err(Refused::error("held", why))
            }
            Status::Waiting => {
                note(&mut task.relayed, text);
                Ok((Told::Waiting, None))
            }
            // A task waiting on the user (never saved so) works all the same.
            Status::Working | Status::NeedsYou => {
                let thread = thread_of(&hub.store, task)?;
                let (entry, queued) = pass_on(hub, task, &thread, words)?;
                Ok((Told::Working { queued }, (now && queued).then_some((thread.id, entry.id))))
            }
            Status::Stopped => Err(stopped(task)),
            Status::Done | Status::Failed => {
                let ended = || format!("\"{}\" has ended: its report came to you already", task.title);
                let by = reopens.ok_or_else(|| Refused::error("ended", ended()))?;
                Ok((resume(hub, &owner, tasks, &id, words, by)?, None))
            }
        }
    })?;
    if let Some((thread, entry_id)) = steer {
        hub.send_cmd(&thread, Cmd::Steer { entry_id })?;
    }
    if matches!(told, Told::Reopened { .. }) {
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
        note(&mut task.relayed, line);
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

/// The task `owner`'s words to its task `id` go to. One that ended over a week ago is in the archive: when its thread
/// works on a task that followed it now, that one is told (it takes no seat); else it comes back to the box only once
/// it may go on, so a refused call leaves it there.
fn out_of_archive(hub: &Hub, owner: &BotConfig, id: &str, by: Reopens) -> Result<String> {
    let Some(archived) = super::archive::task(&hub.store, &owner.id, id) else { return Ok(id.to_owned()) };
    may_go_on(&archived)?;
    let live = tasks::load(&hub.store, &owner.id);
    if let Some(next) = followed_by(&live, &archived) {
        return Ok(next);
    }
    room_to_reopen(hub, owner, &live, archived.source.seated(), by)?;
    super::archive::bring_back(hub, &owner.id, id)?;
    Ok(id.to_owned())
}

/// Whether the bot may have its ended `task` go on: its own work, which wasn't stopped.
fn may_go_on(task: &Task) -> Result<()> {
    bots_own(task)?;
    if task.status == Status::Stopped {
        return Err(stopped(task));
    }
    Ok(())
}

/// What reopening one of `owner`'s tasks takes (`tasks`: its box): one more hop of the turn that reopens it, and a free
/// seat under its ceiling for `seated` work. Answers the task's hops then.
fn room_to_reopen(hub: &Hub, owner: &BotConfig, tasks: &[Task], seated: bool, by: Reopens) -> Result<u8> {
    let hops = match by {
        // A pause near the usage limit tells the user where the chain runs: in the conversation, for a fork's turn.
        Reopens::Turn(chat) => {
            super::next_hop(hub, owner, chats::group_id(chat).unwrap_or(chat), chat).map_err(|brake| match brake {
                super::Brake::Usage(why) => Refused::error("usage", why.to_owned()),
                super::Brake::Rounds(why) => Refused::error("rounds", why),
            })?
        }
        Reopens::Answer(hops) => hops,
    };
    let full = seated && super::dispatch::free_seats(hub, owner, tasks) == 0;
    if let Some(most) = owner.max_threads.filter(|_| full) {
        let why = format!(
            "all {most} of your threads at once are busy: tell_thread it again once one is free (a report comes to \
             you when one is)"
        );
        return Err(Refused::error("full", why));
    }
    Ok(hops)
}

/// The user had `chat` say what [`tell`] just passed on to `bot`'s task `id`: the rounds count from it, as from a
/// message they write in the thread. Saved with the task too, which a thread that starts counts on from.
pub(super) fn starts_over(hub: &Hub, bot: &str, id: &str, chat: &str) -> Result<()> {
    let owner = hub.store.bot(bot)?.ok_or_else(|| anyhow!("unknown bot"))?.config;
    let by = Reopens::Turn(chat);
    let id = &out_of_archive(hub, &owner, id, by)?;
    tasks::change(hub, bot, |tasks| {
        let id = goes_to(tasks, id, Ended::Reopen(by))?;
        let task = tasks::find(tasks, &id)?;
        task.hops = 1;
        if let Some(thread) = task.thread.as_deref().filter(|_| task.status != Status::Waiting) {
            hub.work.answering(thread, 1);
        }
        Ok(())
    })
}

/// The task of the box `tasks` words to its task `id` go to: with [`Ended::Reopen`], the one that followed it on its
/// thread when it ended, else `id` itself.
fn goes_to(tasks: &[Task], id: &str, ended: Ended) -> Result<String> {
    let task = tasks.iter().find(|i| i.id == id).ok_or_else(|| anyhow!("no such task"))?;
    let next = ended.reopens().and_then(|_| followed_by(tasks, task));
    Ok(next.unwrap_or_else(|| id.to_owned()))
}

/// The task of `tasks` that works now on the thread of `task`, when that ended, which followed it there.
fn followed_by(tasks: &[Task], task: &Task) -> Option<String> {
    let thread = task.thread.as_deref().filter(|_| matches!(task.status, Status::Done | Status::Failed))?;
    tasks::of_thread(tasks, thread).map(|next| next.id.clone())
}

fn stopped(task: &Task) -> anyhow::Error {
    let why = format!("\"{}\" was stopped: for more of that work, add a new task", task.title);
    Refused::error("stopped", why)
}

/// The thread a bot's tool's `args` name (`thread`): the id of the task it works or worked on, as the bot knows it.
pub(super) fn named(args: &Value) -> Result<&str> {
    let named = args["thread"].as_str().map(str::trim).filter(|t| !t.is_empty());
    let why = "thread is required: the taskId of the task it works on, from add_task or work_status";
    named.ok_or_else(|| Refused::error("invalid", why.to_owned()))
}

/// What the host posts to a thread for its bot, as its transcript marks it: `from: host` and `relay`; `botReply` for
/// another bot's answer to a routine run's `send_message` (`super::thread_reply`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Passed {
    /// Words passed on (`tell_thread`), which the task keeps.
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

    /// How many of a task's kept words (`Task::relayed`) the words passed on among `posted` (transcript entries'
    /// `data`, in order) are: a repeat of the last is kept once.
    pub fn kept<'a>(posted: impl IntoIterator<Item = &'a Value>) -> usize {
        let mut kept = Vec::new();
        let is_kept = |data: &&Value| Self::of(data) == Some(Self::Told) && !msg_level::of(data).is_ceiling();
        for data in posted.into_iter().filter(is_kept) {
            note(&mut kept, data["text"].as_str().unwrap_or_default());
        }
        kept.len()
    }

    /// What a transcript entry's `data` the bot's chat posted is, if it posted it.
    pub fn of(data: &Value) -> Option<Self> {
        if data["botReply"] == true {
            return Some(Self::Replied { here: data["here"] == true });
        }
        (data["relay"] == true).then_some(Self::Told)
    }
}

/// Posts `words` to `task`'s `thread`, as the capsule of the conversation they are in, if they are in one. Words passed
/// on are kept with the task (`relayed`). Answers the posted entry and whether it waits behind a running turn.
fn pass_on(hub: &Arc<Hub>, task: &mut Task, thread: &BotConfig, words: &Words) -> Result<(Entry, bool)> {
    let Words { text, passed, hold, answers, .. } = *words;
    let mut data = passed.data(text);
    msg_level::stamp_hold(&mut data, hold);
    // Kept words have no level: a new session would read held ones freely.
    if passed == Passed::Told && !hold.access().is_ceiling() {
        note(&mut task.relayed, text);
    }
    // An answer is in its conversation already: only what the bot says there first is copied to theirs.
    let answers_shown = answers.filter(|question| conversation::link_answer(hub, &thread.id, question, &mut data));
    let group = match passed {
        Passed::Told if answers_shown.is_none() => super::exchange::incoming(hub, thread, task, &mut data)?,
        _ => None,
    };
    if answers.is_some() && data.get("conversation").is_none() {
        analytics::capture(hub, Event::AnswerUnlinked, Map::from_iter([("from".to_owned(), passed.giver().into())]));
    }
    let posted = post_to(hub, thread, data)?;
    if let Some(question) = answers_shown {
        conversation::answer_posted(hub, &thread.id, question, &posted.0.id);
    }
    if let Some(group) = group
        && let Err(error) =
            super::exchange::mirror(hub, &group, thread.owner(), &posted.0.id, "followup", text, hold.access())
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't record the follow-up");
    }
    Ok(posted)
}

/// The bot's words reopen its ended task `id` (`tell`), as `by` has it: its thread goes on with them in the session it
/// kept. Unlike the user's message it keeps to the bot's ceiling, and counts as one more hop, as a task added from a
/// report does.
fn resume(hub: &Arc<Hub>, owner: &BotConfig, tasks: &mut [Task], id: &str, words: &Words, by: Reopens) -> Result<Told> {
    let task = tasks::find(tasks, id)?;
    let mut thread = thread_of(&hub.store, task)?;
    let seated = task.source.seated();
    let hops = room_to_reopen(hub, owner, tasks, seated, by)?;
    let task = tasks::find(tasks, id)?;
    reopen(hub, owner, task, &mut thread)?;
    task.hops = hops;
    let asked_there = |id: &&str| {
        let question = hub.store.question(id).ok().flatten();
        question.is_some_and(|q| task.chat.group().is_some_and(|from| from.id == q.page))
    };
    task.question = words.question.filter(asked_there).map(str::to_owned);
    hub.work.answering(&thread.id, hops);
    pass_on(hub, task, &thread, words)?;
    Ok(Told::Reopened { kind: task.kind })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::{Limit, LimitKey};

    fn category(error: &anyhow::Error) -> Option<&'static str> {
        error.downcast_ref::<Refused>().map(|refused| refused.category)
    }

    /// `b1`, with its threads `threads` saved and its box `tasks`.
    fn boxed(max_threads: Option<u8>, threads: &[&str], tasks: &Value) -> Arc<Hub> {
        let hub = hub();
        // The usage brake on, for the tests that pause near the limit.
        let owner = BotConfig { max_threads, pause_near_limit: true, ..bot("b1", "Mika", "/tmp") };
        hub.store.save_bot(&owner).expect("saved");
        for id in threads {
            let thread = BotConfig { thread_of: Some("b1".into()), ..bot(id, "Mika", "/tmp") };
            hub.store.save_bot(&thread).expect("saved");
        }
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        hub
    }

    fn words<'a>(text: &'a str, ended: Ended<'a>) -> Words<'a> {
        Words { text, now: false, passed: Passed::Told, ended, hold: Hold::FREE, question: None, answers: None }
    }

    /// `b1`'s own chat has the thread of its task `id` go on.
    fn told(hub: &Arc<Hub>, id: &str, text: &str) -> Result<Told> {
        tell(hub, "b1", id, &words(text, Ended::Reopen(Reopens::Turn("b1"))))
    }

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

    /// A thread that ended waiting on CI goes on in its own session when the bot tells it to, instead of a new task
    /// starting over in a fresh one.
    #[tokio::test]
    async fn an_ended_task_goes_on_in_its_session_within_the_bots_ceiling() {
        let hub = boxed(
            Some(1),
            &["thread-1", "thread-2"],
            &json!([
                {"id": "i1", "title": "Ship", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
                    "endedAt": 1, "startedAt": 0, "thread": "thread-1", "result": "Waiting on CI.", "hops": 2},
                {"id": "i2", "title": "Docs", "brief": "x", "status": "done", "order": 2, "createdAt": 0,
                    "endedAt": 1, "thread": "thread-2"},
            ]),
        );
        hub.team.start_turn("b1", 2);

        assert_eq!(told(&hub, "i1", "CI is green: merge it.").expect("told"), Told::Reopened { kind: Kind::Work });
        let ship = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!((ship.status, ship.said.as_deref()), (Status::Working, Some("Waiting on CI.")));
        assert_eq!(ship.relayed, ["CI is green: merge it."], "a new session would read it too");
        assert_eq!(ship.hops, 3, "one more in the chain, as a task added from its report");
        let posted = hub.store.history("thread-1", i64::MAX, 10).expect("its transcript");
        assert!(posted.iter().any(|e| e.data["relay"] == true && e.data["text"] == "CI is green: merge it."));

        assert_eq!(category(&told(&hub, "i2", "more").expect_err("every seat taken")), Some("full"));
        assert_eq!(tasks::load(&hub.store, "b1")[1].status, Status::Done, "it stays as it was");

        hub.team.start_turn("b1", 1);
        hub.claude_usage_for_test(95.0);
        tasks::change(&hub, "b1", |tasks| {
            tasks[0].status = Status::Done;
            Ok(())
        })
        .expect("saved");
        assert_eq!(category(&told(&hub, "i2", "more").expect_err("near the usage limit")), Some("usage"));
    }

    /// Ended work goes on in the chain of the chat that has it go on: a fork in a conversation goes no further for how
    /// far the bot's own chat is, nor past the limit because that chat has nothing to do.
    #[tokio::test]
    async fn an_ended_task_goes_on_in_the_chain_of_the_chat_that_reopens_it() {
        let done = json!([{"id": "i1", "title": "Ship", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
            "startedAt": 0, "endedAt": 1, "thread": "thread-1", "hops": 3}]);
        let hub = boxed(None, &["thread-1"], &done);
        let mut owner = hub.store.bot("b1").expect("read").expect("saved").config;
        owner.limits.set(LimitKey::ConversationRounds, Limit { on: true, at: 4 });
        hub.store.save_bot(&owner).expect("saved");
        let fork = chats::id("g1", "b1");
        let reopen = |own: u8, there: u8| {
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &done.to_string()).expect("saved");
            hub.work.answering("thread-1", 3);
            hub.team.start_turn("b1", own);
            hub.team.start_turn(&fork, there);
            tell(&hub, "b1", "i1", &words("go on", Ended::Reopen(Reopens::Turn(&fork))))
        };

        reopen(4, 0).expect("the user's own words, there");
        assert_eq!((hub.work.hops("thread-1"), tasks::load(&hub.store, "b1")[0].hops), (1, 1));
        assert_eq!(category(&reopen(0, 4).expect_err("one round too many")), Some("rounds"));
        assert_eq!(hub.work.hops("thread-1"), 3, "left as it was");
    }

    #[tokio::test]
    async fn a_bot_with_unlimited_threads_always_has_a_seat_to_go_on_in() {
        let hub = boxed(
            None,
            &["thread-1", "thread-2"],
            &json!([
                {"id": "i1", "title": "Ship", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
                    "startedAt": 1, "thread": "thread-1"},
                {"id": "i2", "title": "Docs", "brief": "x", "status": "done", "order": 2, "createdAt": 0,
                    "endedAt": 1, "thread": "thread-2"},
            ]),
        );
        assert_eq!(told(&hub, "i2", "more").expect("told"), Told::Reopened { kind: Kind::Work });
        assert_eq!(tasks::load(&hub.store, "b1")[1].status, Status::Working);
    }

    /// An ended task whose thread went on with a following one is told there, a failed one goes on as a done one
    /// does, a late answer never reopens, and the archive gives back only the bot's own work it may go on with, and
    /// only when it can.
    #[tokio::test]
    async fn words_follow_the_thread_a_late_answer_never_reopens_and_the_archive_gives_back_only_what_may_go_on() {
        let hub = boxed(
            Some(3),
            &["thread-1", "thread-2", "thread-3"],
            &json!([
                {"id": "i1", "title": "Ship", "brief": "x", "status": "done", "order": 1, "createdAt": 0,
                    "endedAt": 1, "thread": "thread-1"},
                {"id": "i2", "title": "Merge", "brief": "x", "status": "working", "order": 2, "createdAt": 0,
                    "startedAt": 1, "thread": "thread-1"},
                {"id": "i3", "title": "Docs", "brief": "x", "status": "failed", "order": 3, "createdAt": 0,
                    "endedAt": 1, "thread": "thread-2"},
            ]),
        );
        let task = |id: &str| tasks::load(&hub.store, "b1").into_iter().find(|i| i.id == id);

        assert_eq!(told(&hub, "i1", "CI is green").expect("told"), Told::Working { queued: false });
        assert_eq!(task("i1").map(|i| i.status), Some(Status::Done), "its thread works the task that followed");
        assert_eq!(task("i2").map(|i| i.relayed), Some(vec!["CI is green".to_owned()]));
        let posted = hub.store.history("thread-1", i64::MAX, 10).expect("its transcript");
        assert!(posted.iter().any(|e| Passed::of(&e.data) == Some(Passed::Told)));
        let replied = Passed::Replied { here: false }.data("Q");
        let posted = [Passed::Told.data("B"), Passed::Told.data("B"), replied, Passed::Told.data(" B ")];
        let posted = [&posted[..], &[Passed::Told.data("C")]].concat();
        assert_eq!(
            Passed::kept(&posted),
            2,
            "a repeat is kept once, as the task keeps it, and a bot's answer isn't kept"
        );

        let late = Words { now: true, ..words("Prod.", Ended::Refuse) };
        let late = tell(&hub, "b1", "i3", &late).expect_err("too late");
        assert_eq!(category(&late), Some("ended"));
        let docs = task("i3").expect("there");
        assert_eq!((docs.status, docs.relayed.len()), (Status::Failed, 0), "a late answer never reopens");
        assert_eq!(
            told(&hub, "i3", "try again").expect("told"),
            Told::Reopened { kind: Kind::Work },
            "a failed task goes on too"
        );

        // Ended over a week ago: in the archive, its thread parked.
        let archived = |id: &str, more: &Value| {
            let mut task = json!({"id": id, "title": id, "brief": "x", "status": "done", "order": 4, "createdAt": 0,
                "endedAt": 1, "thread": "thread-3"});
            task.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            (id.to_owned(), Some("thread-3".to_owned()), 1, task.to_string())
        };
        let rows = [
            archived("a1", &json!({"source": {"kind": "user"}})),
            archived("a2", &json!({"status": "stopped"})),
            archived("a3", &json!({})),
        ];
        hub.store.archive_tasks("b1", &rows).expect("archived");
        let parked = hub.store.bot("thread-3").expect("read").expect("there").config;
        hub.store.park_thread(&parked).expect("parked");
        let left_there = |id: &str| task(id).is_none() && hub.store.archived_task("b1", id).expect("read").is_some();
        for (id, refused) in [("a1", "users"), ("a2", "stopped")] {
            assert_eq!(category(&told(&hub, id, "go on").expect_err("refused")), Some(refused));
            assert!(left_there(id), "{id} is left there");
        }
        // Two seats taken of two, then one more hop than the chain takes: refused before it leaves the archive.
        let owner = hub.store.bot("b1").expect("read").expect("there").config;
        hub.store.save_bot(&BotConfig { max_threads: Some(2), ..owner.clone() }).expect("saved");
        assert_eq!(category(&told(&hub, "a3", "go on").expect_err("every seat taken")), Some("full"));
        hub.store.save_bot(&owner).expect("saved");
        hub.team.start_turn("b1", 1);
        hub.claude_usage_for_test(95.0);
        assert_eq!(category(&told(&hub, "a3", "go on").expect_err("near the usage limit")), Some("usage"));
        assert!(left_there("a3"), "a refused one is left there");
        assert!(hub.store.parked_thread("thread-3").expect("read").is_some(), "its thread stays parked");

        hub.team.start_turn("b1", 0);
        assert_eq!(told(&hub, "a3", "go on").expect("told"), Told::Reopened { kind: Kind::Work });
        assert_eq!(task("a3").map(|i| i.status), Some(Status::Working), "back from the archive, going on");

        // Every seat taken now, and an archived task whose thread went on with a following one: told there, as
        // that takes no seat, and it stays in the archive.
        let mut on = archived("a4", &json!({}));
        on.3 = on.3.replace("thread-3", "thread-1");
        on.1 = Some("thread-1".to_owned());
        hub.store.archive_tasks("b1", &[on]).expect("archived");
        assert!(matches!(told(&hub, "a4", "rebase it").expect("told"), Told::Working { .. }));
        assert!(left_there("a4"), "it stays in the archive");
        let merge = task("i2").expect("there").relayed;
        assert_eq!(merge.last().map(String::as_str), Some("rebase it"), "the following task is told");
    }
}
