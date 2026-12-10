//! Talking to a thread: the user writes to the thread that works, or worked, one of the bot's own tasks, as to a
//! chat. The thread is a bot with an actor, so the message is a message in the thread's own chat: it waits behind a
//! running turn, can be sent now or removed, and starts a turn when none runs. A task that ended is reopened by
//! the first message, and reports again when that turn ends. A routine's run and another bot's request take none:
//! their result has an owner already. The bot's chat talks to a thread in `tell`, with the pieces here.

use super::tasks::{self, Source, Status, Task};
use super::{prompts, worktree};
use crate::LockExt;
use crate::hub::{BotStatus, Hub};
use crate::store::{BotConfig, Entry, Store, now_ms};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// What a task keeps of the user's words for its next report at most.
const TOLD_KEPT: usize = 20;

/// A message a thread didn't take, with why for analytics (`category`).
pub use crate::analytics::Refused;

/// Whether `task` takes words at all: the bot's own work does; a routine's run and another bot's request have an
/// owner for their result already.
pub(super) fn writable(task: &Task) -> Result<()> {
    let whose = match &task.source {
        Source::Bot | Source::User => return Ok(()),
        Source::Routine { .. } => "a routine's run",
        Source::Request { .. } => "another bot's request",
    };
    let why = format!("\"{}\" is {whose}: it can be read and stopped, not written to", task.title);
    Err(Refused::error("read_only", why))
}

/// The thread that takes the user's messages for `task`, or why it takes none.
pub(super) fn thread_of(store: &Store, task: &Task) -> Result<BotConfig> {
    writable(task)?;
    let title = &task.title;
    let Some(thread) = task.thread.as_deref() else {
        let why = format!("\"{title}\" hasn't started yet: there is nothing to write to");
        return Err(Refused::error("not_started", why));
    };
    let row = store.bot(thread)?.filter(|row| !row.deleted);
    let gone = || Refused::error("gone", format!("\"{title}\" ended too long ago to write to: add new work instead"));
    Ok(row.ok_or_else(gone)?.config)
}

/// The thread behind `bot`'s task `id`, for what is done to a message that waits in its thread (`steer`, `unqueue`).
/// The caller names the bot and the task, never a thread: the task must be this bot's, and its own work.
pub fn thread(hub: &Hub, bot: &str, id: &str) -> Result<String> {
    let mut tasks = tasks::load(&hub.store, bot);
    Ok(thread_of(&hub.store, tasks::find(&mut tasks, id)?)?.id)
}

/// The user's messages that wait for their turn in `thread`.
fn waiting(store: &Store, thread: &str) -> Vec<Entry> {
    store.queued_messages(thread).unwrap_or_else(|error| {
        tracing::warn!(thread, error = format!("{error:#}"), "couldn't read a thread's waiting messages");
        Vec::new()
    })
}

/// Whether a message of the user's still waits for its turn in `thread`: its task isn't over until that
/// turn is, and nothing ends the thread meanwhile.
pub(super) fn unheard(store: &Store, thread: &str) -> bool {
    !waiting(store, thread).is_empty()
}

/// `task`'s thread is closed for the task to start again (it gave way, or got a new brief): what the user wrote to
/// its thread and no turn took yet goes with the task, as what they said since.
pub(super) fn carry(store: &Store, task: &mut Task, thread: &str) {
    // What the host wrote there isn't the user's: what its chat passed on is with the task already (`tell`), and a
    // thread's new session isn't asked for the report the old one owed.
    // ponytail: a waiting message's files stay behind (only their names go); move them to the new thread if users
    // miss them.
    for entry in waiting(store, thread).into_iter().filter(|e| e.data["from"] != "host") {
        note(&mut task.notes, &carried(&entry.data));
    }
}

/// A waiting message as the task that starts again keeps it: its words and the names of the files left behind.
fn carried(data: &Value) -> String {
    let left = data["attachments"].as_array().is_some_and(|a| !a.is_empty());
    format!("{}{}", written(data), if left { " (those files stayed behind)" } else { "" })
}

/// One message the user wrote to a thread, as its task keeps it: the words, and the names of the files sent with them.
pub fn written(data: &Value) -> String {
    let text = data["text"].as_str().unwrap_or_default().trim();
    let names: Vec<&str> =
        data["attachments"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
    match (text.is_empty(), names.is_empty()) {
        (_, true) => text.to_owned(),
        (true, false) => format!("[sent files: {}]", names.join(", ")),
        (false, false) => format!("{text} [sent files: {}]", names.join(", ")),
    }
}

pub(super) fn note(notes: &mut Vec<String>, words: &str) {
    let words = words.trim();
    if !words.is_empty() && notes.last().map(String::as_str) != Some(words) {
        notes.push(words.to_owned());
    }
}

/// A task that ended works again, in the thread it had: under Threads, timed from now, counted against the bot's
/// threads at once even past the ceiling (the user asked). Its worktree, if it was kept, is its folder again. A
/// restart that cuts this turn off ends it: the work was done once, and isn't done again from its brief.
pub(super) fn reopen(hub: &Hub, owner: &BotConfig, task: &mut Task, thread: &mut BotConfig) -> Result<()> {
    task.said = task.result.take().or(task.said.take());
    task.status = Status::Working;
    task.restarted = true;
    task.started_at = Some(now_ms());
    task.ended_at = None;
    task.failure = None;
    task.new_round();
    // A worktree being looked over (`Settling`: its task just ended) is in use again too, which the look then leaves.
    // ponytail: that look may still remove an untouched one; the thread then fails to start in it and says so. Hold
    // the look until no message can come if that ever shows.
    if let Some(kept) = task.worktree.as_mut().filter(|w| worktree::usable(w)) {
        kept.left = worktree::Left::InUse;
    } else {
        back_to_folder(hub, task.folder(owner), thread)?;
    }
    Ok(())
}

/// Moves `thread` to `folder` (its task's, the one a thread without a worktree works in) when the one it works in is
/// gone (its worktree had nothing in it and went, or its thread removed it).
pub(super) fn back_to_folder(hub: &Hub, folder: String, thread: &mut BotConfig) -> Result<()> {
    if Path::new(&thread.cwd).is_dir() {
        return Ok(());
    }
    thread.cwd = folder;
    let _g = hub.emit_lock.locked();
    hub.store.save_bot(thread)?;
    Ok(())
}

/// The user writes `text` to the thread of `bot`'s task `id`, with the files uploaded to that thread (`uploads`,
/// their ids). A turn that runs there makes it wait, as in a chat; a task that ended is reopened and its thread's
/// actor started again, which resumes its session where the agent can. `nonce`: the client's, so a message sent
/// twice is one. Answers `{entry, reopened, queued}`: the message as the thread's transcript holds it, whether it
/// reopened the task, and whether it waits behind a running turn (both null for a message sent before).
pub fn message(hub: &Arc<Hub>, bot: &str, id: &str, text: &str, uploads: &[String], nonce: &str) -> Result<Value> {
    // A plan thread's `/start`, and the start card a message ends.
    if let Some(answered) = super::plan::on_message(hub, bot, id, text, nonce)? {
        return Ok(answered);
    }
    send(hub, bot, id, text, nonce, Author::User { uploads }, |_, _| Ok(()))
}

/// Who writes a message to a task's thread.
#[derive(Clone, Copy)]
pub(super) enum Author<'a> {
    /// The user, with the files they uploaded to it.
    User { uploads: &'a [String] },
    /// An outside app (`external`), with no files: its words are marked as its own.
    App(&'a super::external::StartedBy),
}

/// [`message`] from `author`; `check` sees the task and its bot under the box's lock before anything is written (an
/// archived task's also before it leaves the archive).
pub(super) fn send(
    hub: &Arc<Hub>,
    bot: &str,
    id: &str,
    text: &str,
    nonce: &str,
    author: Author,
    check: impl Fn(&Task, &BotConfig) -> Result<()>,
) -> Result<Value> {
    let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    // A thread that ended over a week ago is in the archive: it comes back to be written to, once `check` lets the
    // message through, so a refused one leaves it where it was.
    super::archive::bring_back_if(hub, bot, id, |archived| check(archived, &owner))?;
    // Under the box's lock to the end: the task's end and the dispatcher's look at its thread come before all of
    // this or after it, so neither ends a thread a message is on its way to.
    let (entry, reopened, queued) = tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        let (task_id, ended) = (task.id.clone(), task.status.ended());
        let mut thread = thread_of(&hub.store, task)?;
        // A message sent already is answered as it was, before `check`: it sends nothing, so no limit applies. An
        // app's `clientRequestId` answers for its days only (`external::KEPT_MS`): past them it is a new message.
        let sent = Some(nonce).filter(|n| !n.is_empty()).and_then(|n| hub.store.find_by_nonce(&thread.id, n));
        let kept = |e: &Entry| !matches!(author, Author::App(_)) || now_ms() - e.created_at <= super::external::KEPT_MS;
        if let Some(sent) = sent.filter(kept) {
            return Ok((sent, None, None));
        }
        check(task, &owner)?;
        // Its thread may be on a task that followed it by now: the message is for that session all the same.
        let reopened = ended && tasks::of_thread(tasks, &thread.id).is_none();
        let uploads = match author {
            Author::User { uploads } => uploads,
            Author::App(_) => &[],
        };
        let root = crate::chat::uploads::root(&thread);
        let attachments = crate::chat::uploads::resolve_all(&root, uploads)?;
        let mut data = json!({"text": text, "clientNonce": nonce, "attachments": attachments});
        if let Author::App(by) = author {
            by.mark(&mut data, text);
        }
        let (entry, queued) = post_to(hub, &thread, data)?;
        if reopened {
            // Apply the task's in-memory reopen now, but only commit the close-generation bump after all fallible
            // work above succeeded: a rejected message must not strand a close by advancing the generation while
            // `tasks::change` rolls its task edits back. `reopen` itself is infallible in practice but returns a
            // Result, so it stays before the bump too.
            reopen(hub, &owner, tasks::find(tasks, &task_id)?, &mut thread)?;
            let id = task_id.clone();
            // `tasks::change` already holds `boxes` here, the same lock close checks take: moving the entry
            // under `reopen` alone is atomic with respect to every close check.
            {
                let mut reopen = hub.work.reopen.locked();
                let entry = reopen.entry(id.clone()).or_default();
                entry.seq = entry.seq.wrapping_add(1);
                entry.blocked = false;
            }
            let seated = tasks.iter().find(|i| i.id == id).is_some_and(|task| task.source.seated());
            let over = tasks::over_ceiling(tasks::in_seats(tasks), owner.max_threads);
            if let Some(over) = over.filter(|_| seated) {
                tasks::note_over_ceiling(hub, over, tasks::OverCeiling::Reopened);
            }
        }
        Ok((entry, Some(reopened), Some(queued)))
    })?;
    if reopened == Some(true) {
        // It shows under Threads again, and what follows the bot from outside its chat counts it working.
        super::dispatch(hub, bot);
    }
    Ok(json!({"entry": entry, "reopened": reopened, "queued": queued}))
}

/// Posts `data` to `thread`'s chat as a message, its actor started again if it ended. Answers the entry, and whether
/// it waits behind a running turn.
pub(super) fn post_to(hub: &Arc<Hub>, thread: &BotConfig, data: Value) -> Result<(Entry, bool)> {
    if !hub.has_actor(&thread.id) {
        hub.spawn_bot(thread.clone());
    }
    let queued = matches!(hub.runtime(&thread.id).status, BotStatus::Working | BotStatus::NeedsYou);
    Ok((crate::chat::messages::post(hub, thread, data)?, queued))
}

/// Starts `thread`'s actor for something done to its chat (a rewind) when its task ended and so it stopped. Answers
/// whether it was started here, for [`rest`] once that is done. Under the box's lock, as a message's check and start
/// is, so the two never start it twice.
pub fn wake(hub: &Arc<Hub>, thread: &str) -> Result<bool> {
    let _g = hub.work.boxes.locked();
    if hub.has_actor(thread) {
        return Ok(false);
    }
    let row = hub.store.bot(thread)?.filter(|row| !row.deleted).ok_or_else(|| anyhow!("unknown thread"))?;
    hub.spawn_bot(row.config);
    Ok(true)
}

/// Stops the actor [`wake`] started for `bot`'s `thread` again, as the dispatcher does when its task ends, unless a
/// message reopened its task meanwhile (looked at under the box's lock, which `send` holds to the actor).
pub fn rest(hub: &Hub, bot: &str, thread: &str) {
    let _g = hub.work.boxes.locked();
    if !tasks::thread_works(&hub.store, bot, thread) {
        hub.stop_actor(thread);
    }
}

/// Refuses a task the user started as a thread: it is theirs, not the bot's to steer or write to. A plan thread,
/// opened from the bot's chat, is the bot's too ([`Task::seen_by_bot`]).
pub(super) fn bots_own(task: &Task) -> Result<()> {
    if !task.seen_by_bot() {
        let why = "that thread is one the user started: it's theirs to steer, not yours".to_owned();
        return Err(Refused::error("users", why));
    }
    Ok(())
}

/// A turn of thread `cfg` begins for what the user wrote to its thread (`words`, each message's): the task's next
/// report ends with them, and a session that starts the task again reads them.
pub fn heard(hub: &Hub, cfg: &BotConfig, words: &[String]) {
    super::update(hub, cfg, "what the user wrote to it", |task| {
        for words in words.iter().map(|w| w.trim()).filter(|w| !w.is_empty()) {
            // A thread the user started (`startThread`) already holds its opening message in `task.brief`; its report
            // still quotes it (`told`).
            if !prompts::opening(task, words) {
                note(&mut task.notes, words);
            }
            task.told.push(words.to_owned());
        }
        let over = task.told.len().saturating_sub(TOLD_KEPT);
        task.told.drain(..over);
    });
}

/// What [`heard`] kept of `words` goes: those messages went back to wait (the agent dropped them with its turn), and
/// their own turn hears them again.
pub fn unhear(hub: &Hub, cfg: &BotConfig, words: &[String]) {
    super::update(hub, cfg, "what the user wrote to it", |task| {
        for words in words.iter().rev().map(|words| words.trim()) {
            for kept in [&mut task.told, &mut task.notes] {
                if kept.last().is_some_and(|last| last == words) {
                    kept.pop();
                }
            }
        }
    });
}

/// What a new session of thread `cfg` is told before `writer`'s message, when the session that did its task can't
/// be picked up: the task, what was said about it and what it reported.
pub fn picked_up(store: &Store, cfg: &BotConfig, writer: prompts::Writer) -> Option<String> {
    super::task_of(store, cfg).map(|task| prompts::picked_up(&task, writer))
}

/// What a new session of thread `cfg` is told before the task its bot handed on to it there ("in this same
/// thread"), when the session that did the earlier one can't be picked up (its folder went, say): the earlier task.
pub fn went_on(store: &Store, cfg: &BotConfig) -> Option<String> {
    let tasks = tasks::load(store, cfg.thread_of.as_deref()?);
    let task = tasks::of_thread(&tasks, &cfg.id).filter(|task| task.began && task.source == Source::Bot)?;
    let on_thread = |i: &&Task| i.id != task.id && i.status.ended() && i.thread.as_deref() == Some(&cfg.id);
    let earlier = tasks.iter().filter(on_thread).max_by_key(|i| i.ended_at)?;
    Some(prompts::went_on(earlier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    fn task(more: &Value) -> Task {
        let mut task = json!({"id": "i1", "title": "Fix login", "brief": "x", "status": "done", "order": 1,
            "createdAt": 0, "thread": "thread-1"});
        task.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
        serde_json::from_value(task).expect("a task")
    }

    #[test]
    fn only_the_bots_own_work_whose_thread_is_there_takes_a_message() {
        let hub = hub();
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        let refusal = |task: &Task| thread_of(&hub.store, task).expect_err("refused");
        let refused = |task: &Task| refusal(task).to_string();
        let category = |task: &Task| refusal(task).downcast_ref::<Refused>().map(|refused| refused.category);
        assert_eq!(category(&task(&json!({}))), Some("gone"));
        assert_eq!(category(&task(&json!({"source": {"kind": "request"}}))), Some("read_only"));
        assert_eq!(category(&task(&json!({"status": "waiting", "thread": null}))), Some("not_started"));
        assert_eq!(refused(&task(&json!({}))), "\"Fix login\" ended too long ago to write to: add new work instead");
        hub.store.save_bot(&thread).expect("saved");
        assert_eq!(thread_of(&hub.store, &task(&json!({}))).expect("its thread").id, "thread-1");
        assert_eq!(
            refused(&task(&json!({"source": {"kind": "routine", "id": "r", "run": "u"}}))),
            "\"Fix login\" is a routine's run: it can be read and stopped, not written to"
        );
        assert_eq!(
            refused(&task(&json!({"source": {"kind": "request"}}))),
            "\"Fix login\" is another bot's request: it can be read and stopped, not written to"
        );
        assert_eq!(
            refused(&task(&json!({"status": "waiting", "thread": null}))),
            "\"Fix login\" hasn't started yet: there is nothing to write to"
        );
    }

    #[test]
    fn a_message_of_files_alone_is_told_by_their_names() {
        let files = json!([{"name": "shot.png"}, {"name": "log.txt"}]);
        assert_eq!(written(&json!({"text": "", "attachments": files})), "[sent files: shot.png, log.txt]");
        assert_eq!(written(&json!({"text": " see ", "attachments": files})), "see [sent files: shot.png, log.txt]");
        assert_eq!(written(&json!({"text": "see", "attachments": []})), "see");
        let carried_files = carried(&json!({"text": "see", "attachments": files}));
        assert_eq!(carried_files, "see [sent files: shot.png, log.txt] (those files stayed behind)");
        assert_eq!(carried(&json!({"text": "see"})), "see");
    }

    #[tokio::test]
    async fn files_sent_to_a_thread_are_its_own_uploads() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let root = crate::chat::uploads::root(&thread);
        let upload = uuid::Uuid::new_v4().to_string();
        crate::chat::uploads::append(&root, &upload, "shot.png", 0, b"png", true).expect("uploaded");
        let sent = message(&hub, "b1", "i1", "", std::slice::from_ref(&upload), "n1").expect("sent");
        assert_eq!(sent["entry"]["botId"], "thread-1");
        assert_eq!(sent["entry"]["data"]["attachments"][0]["name"], "shot.png");
        let unknown = [uuid::Uuid::new_v4().to_string()];
        assert!(message(&hub, "b1", "i1", "", &unknown, "n2").is_err(), "only the thread's own uploads");
    }

    /// A message with an invalid upload must be rolled back completely: no task changes, no message, and above all
    /// no reopen-generation bump that would invalidate an in-flight close and strand its worktree at `Settling`.
    #[tokio::test]
    async fn a_rejected_upload_leaves_an_in_flight_close_current() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved bot");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved thread");
        let ended = task(&json!({"id": task_id, "status": "done", "endedAt": 5, "thread": thread_id}));
        tasks::change(&hub, &bot_id, |all| {
            *all = vec![ended.clone()];
            Ok(())
        })
        .expect("saved ended task");

        // The in-flight close captured generation 0 for this task.
        let before = hub.work.reopen_seq(&task_id);
        let unknown = [uuid::Uuid::new_v4().to_string()];
        assert!(message(&hub, &bot_id, &task_id, "retry", &unknown, "bad-upload").is_err(), "upload rejected");
        assert_eq!(hub.work.reopen_seq(&task_id), before, "a rejected message must not advance the generation");
        assert!(hub.work.close_is_current(&hub, &task_id, before), "the in-flight close stays current");
        let after = tasks::load(&hub.store, &bot_id);
        assert_eq!(after.len(), 1, "no task was added");
        assert_eq!(after[0].status, Status::Done, "the task stays ended");
        assert_eq!(after[0].result.as_deref(), ended.result.as_deref(), "its report is untouched");
        assert!(hub.store.find_by_nonce(&thread_id, "bad-upload").is_none(), "no message was written");
        let raw = hub.store.kv_get(&format!("{}{}", tasks::PREFIX, bot_id)).expect("work.<bot>");
        println!("WORK_KV_SNAPSHOT rejected-upload-reopen {bot_id} {raw}");
    }

    /// The normal path still bumps the generation and reopens the task once all checks succeed.
    #[tokio::test]
    async fn a_valid_message_still_bumps_the_reopen_generation() {
        use crate::chat::calls::context::tests::{bot, hub};
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (bot_id, thread_id, task_id) = (format!("b-{tag}"), format!("thread-{tag}"), format!("i-{tag}"));
        let hub = hub();
        hub.store.save_bot(&bot(&bot_id, "Mika", "/tmp")).expect("saved bot");
        let thread = BotConfig { thread_of: Some(bot_id.clone()), ..bot(&thread_id, "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved thread");
        let ended = task(&json!({"id": task_id, "status": "done", "endedAt": 5, "thread": thread_id}));
        tasks::change(&hub, &bot_id, |all| {
            *all = vec![ended];
            Ok(())
        })
        .expect("saved ended task");
        let before = hub.work.reopen_seq(&task_id);
        let sent = message(&hub, &bot_id, &task_id, "one more thing", &[], "ok-upload").expect("sent");
        assert_eq!(sent["reopened"], true, "the task reopened");
        assert_eq!(hub.work.reopen_seq(&task_id), before + 1, "the generation advanced once");
        assert!(!hub.work.close_is_current(&hub, &task_id, before), "a stale close is invalidated");
        let after = tasks::load(&hub.store, &bot_id);
        assert_eq!(after[0].status, Status::Working, "the task is at work again");
    }

    #[test]
    fn a_reopened_task_works_again_and_keeps_what_it_reported() {
        let hub = hub();
        let owner = bot("b1", "Mika", "/tmp");
        let mut thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere/it/went") };
        let mut task = task(&json!({"result": "All green.", "endedAt": 5, "startedAt": 1, "progress": "half"}));
        reopen(&hub, &owner, &mut task, &mut thread).expect("reopened");
        assert_eq!((task.status, task.ended_at, task.result.as_deref()), (Status::Working, None, None));
        assert!(task.progress.is_none() && task.settling.is_none(), "a new round owes nothing yet");
        assert!(task.restarted, "cut off now, it ends: it isn't done again from its brief");
        assert_eq!(task.said.as_deref(), Some("All green."));
        assert!(task.started_at.is_some_and(|at| at > 1), "timed from now");
        assert_eq!(thread.cwd, "/tmp", "a folder that went is the bot's again");
    }

    #[test]
    fn a_new_session_of_work_that_went_on_in_a_thread_hears_the_work_before_it() {
        let hub = hub();
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        let earlier = task(&json!({"id": "i0", "title": "Merge it", "said": "Merged.", "endedAt": 5}));
        let next = |more: &Value| {
            let mut next = json!({"id": "i1", "title": "Ship it", "status": "working", "began": true});
            next.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            task(&next)
        };
        let box_of = |tasks: Vec<Task>| {
            tasks::change(&hub, "b1", |all| {
                *all = tasks;
                Ok(())
            })
            .expect("saved");
        };
        box_of(vec![earlier.clone(), next(&json!({}))]);
        let told = went_on(&hub.store, &cfg).expect("the earlier work");
        assert!(told.contains("you worked on \"Merge it\" in this thread before") && told.contains("Merged."));
        // A thread's first task, or one the user wrote to, has nothing before it to tell of.
        box_of(vec![earlier.clone(), next(&json!({"began": false}))]);
        assert_eq!(went_on(&hub.store, &cfg), None);
        box_of(vec![earlier, next(&json!({"source": {"kind": "user"}}))]);
        assert_eq!(went_on(&hub.store, &cfg), None);
    }

    #[test]
    fn what_the_user_wrote_stays_with_the_task_for_its_report_and_its_next_session() {
        let hub = hub();
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let words: Vec<String> = (0..=TOLD_KEPT).map(|n| format!(" word {n} ")).collect();
        heard(&hub, &cfg, &words);
        let task = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(task.told.len(), TOLD_KEPT, "the newest are kept");
        assert_eq!((task.told[0].as_str(), task.notes[0].as_str()), ("word 1", "word 0"));
    }

    #[test]
    fn words_that_went_back_to_wait_are_the_tasks_once() {
        let hub = hub();
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let words = |said: &[&str]| said.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        heard(&hub, &cfg, &words(&["earlier"]));
        // Two messages joined a turn its agent dropped: their own turn hears them again.
        heard(&hub, &cfg, &words(&["one", "two"]));
        unhear(&hub, &cfg, &words(&["one", "two"]));
        heard(&hub, &cfg, &words(&["one", "two"]));
        let task = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(task.told, words(&["earlier", "one", "two"]));
        assert_eq!(task.notes, words(&["earlier", "one", "two"]));
    }

    #[test]
    fn a_user_started_threads_opening_message_is_not_duplicated_into_notes() {
        let hub = hub();
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        let initial = task(&json!({
            "id": "i1", "title": "Fix login", "brief": "Fix login", "status": "working",
            "source": {"kind": "user"},
        }));
        tasks::change(&hub, "b1", |all| {
            *all = vec![initial];
            Ok(())
        })
        .expect("saved");
        heard(&hub, &cfg, &["Fix login".to_owned()]);
        let after_first = tasks::load(&hub.store, "b1").remove(0);
        assert!(after_first.notes.is_empty(), "opening message already lives in task.brief");
        assert_eq!(after_first.told, ["Fix login"], "its report still quotes it");
        // A retried turn hears the opening message again, still as the thread's first.
        let again = ["Fix login".to_owned()];
        let retried = prompts::picked_up(&after_first, prompts::Writer::User { written: &again });
        assert!(retried.contains("the user opened this thread"), "{retried}");
        // The thread's next message, in a new session, is not taken for its opening one.
        let written = ["continue".to_owned()];
        let next = prompts::picked_up(&after_first, prompts::Writer::User { written: &written });
        assert!(next.contains("You worked on \"Fix login\" before"), "{next}");
        heard(&hub, &cfg, &["Also check logout".to_owned()]);
        let after_second = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(after_second.notes, ["Also check logout"]);
    }
}
