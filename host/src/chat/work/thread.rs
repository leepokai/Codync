//! Talking to a thread: the user writes to the thread that works, or worked, one of the bot's own tasks, as to a
//! chat. The thread is a bot with an actor, so the message is a message in the thread's own chat: it waits behind a
//! running turn, can be sent now or removed, and starts a turn when none runs. A task that ended is reopened by
//! the first message, and reports again when that turn ends. A routine's run takes words as any thread does: what the
//! user wrote while it ran is noted in the run's result, and once that result is posted a reopened run answers in
//! its thread alone (`sources::deliver`). The bot's chat talks to a thread in `tell`, with the pieces here.

use super::tasks::{self, Kind, Source, Status, Task};
use super::{plan::start, prompts, worktree};
use crate::agent::bot::Cmd;
use crate::hub::{ActorGone, BotStatus, Hub};
use crate::store::{BotConfig, Entry, Store, now_ms};
use crate::{LockExt, chat::messages};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a task keeps of the user's words for its next report at most.
const TOLD_KEPT: usize = 20;

/// A message a thread didn't take, with why for analytics (`category`).
pub use crate::analytics::Refused;

pub(super) fn write_target<'a>(task: &'a Task, expected: Option<&str>) -> Result<&'a str> {
    let title = &task.title;
    if expected.is_some_and(|expected| task.thread.as_deref() != Some(expected)) {
        let why = format!("\"{title}\" changed threads: refresh the task before writing to it");
        return Err(Refused::error("thread_changed", why));
    }
    let Some(thread) = task.thread.as_deref() else {
        let why = format!("\"{title}\" hasn't started yet: there is nothing to write to");
        return Err(Refused::error("not_started", why));
    };
    Ok(thread)
}

/// The thread that takes the user's messages for `task`, or why it takes none.
pub(super) fn thread_of(store: &Store, task: &Task) -> Result<BotConfig> {
    resolve_thread(store, task, None)
}

fn resolve_thread(store: &Store, task: &Task, expected: Option<&str>) -> Result<BotConfig> {
    let thread = write_target(task, expected)?;
    let row = store.bot(thread)?.filter(|row| !row.deleted);
    let gone =
        || Refused::error("gone", format!("\"{}\" ended too long ago to write to: add new work instead", task.title));
    Ok(row.ok_or_else(gone)?.config)
}

/// The thread behind `bot`'s task `id`, for what is done to a message that waits in its thread (`steer`, `unqueue`).
/// The caller names the bot and the task, never a thread: the task must be this bot's, and its own work.
pub fn thread(hub: &Hub, bot: &str, id: &str) -> Result<String> {
    let mut tasks = tasks::load(&hub.store, bot);
    Ok(thread_of(&hub.store, tasks::find(&mut tasks, id)?)?.id)
}

pub(crate) fn send_cmd_to_thread(hub: &Hub, bot: &str, id: &str, expected: &str, cmd: Cmd) -> Result<()> {
    let _guard = hub.work.boxes.locked();
    let mut tasks = tasks::load(&hub.store, bot);
    let thread = resolve_thread(&hub.store, tasks::find(&mut tasks, id)?, Some(expected))?;
    hub.send_cmd(&thread.id, cmd)
}

pub fn upload_root(hub: &Hub, bot: &str, id: &str, expected: Option<&str>) -> Result<PathBuf> {
    super::archive::bring_back_if(hub, bot, id, |archived| {
        if expected.is_some() {
            write_target(archived, expected)?;
        }
        Ok(())
    })?;
    let _g = hub.work.boxes.locked();
    let mut tasks = tasks::load(&hub.store, bot);
    let thread = resolve_thread(&hub.store, tasks::find(&mut tasks, id)?, expected)?;
    Ok(crate::chat::uploads::root(&thread))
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
    for entry in waiting(store, thread).into_iter().filter(|e| e.data["from"] != "host" && !e.is_plan_start_choice()) {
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
        (true, false) => format!("(sent files: {})", names.join(", ")),
        (false, false) => format!("{text} (sent files: {})", names.join(", ")),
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
    // A run whose result its routine couldn't save yet (`sources::deliver` failed; the next host start tries again)
    // stays ended: reopened, what followed would take that result's place and its routine would never see it end.
    // Once reopened (`sources::run_over`) its report goes to the bot's chat as the bot's own work's does.
    if task.source.is_routine() && !super::sources::run_over(task) && task.report.is_some() {
        let why = format!("\"{}\"'s result isn't saved yet: write to it once Codync has restarted", task.title);
        return Err(Refused::error("unsaved", why));
    }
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
pub fn message(
    hub: &Arc<Hub>,
    bot: &str,
    id: &str,
    expected: Option<&str>,
    text: &str,
    uploads: &[String],
    nonce: &str,
) -> Result<Value> {
    super::plan::on_message(hub, bot, id, expected, text, nonce, |start_card| {
        send(hub, bot, id, text, nonce, Author::User { uploads, expected, start_card }, |_, _| Ok(()))
    })
}

/// Who writes a message to a task's thread.
#[derive(Clone, Copy)]
pub(super) enum Author<'a> {
    /// The user, with their files, expected thread and the plan card open when the message arrived.
    User { uploads: &'a [String], expected: Option<&'a str>, start_card: Option<&'a str> },
    /// An outside app (`external`), with no files: its words are marked as its own.
    App(&'a super::external::StartedBy),
    /// Recovery uses the exact stored entry, including messages with no client nonce.
    SavedFeedback { entry: &'a str, thread: &'a str },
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
    let expected = match author {
        Author::User { expected, .. } => expected,
        Author::App(_) => None,
        Author::SavedFeedback { thread, .. } => Some(thread),
    };
    super::archive::bring_back_if(hub, bot, id, |archived| {
        if expected.is_some() {
            write_target(archived, expected)?;
        }
        check(archived, &owner)
    })?;
    // Hold the box lock through mailbox acceptance so the dispatcher can't end the thread mid-send.
    let guard = hub.work.boxes.locked();
    let mut saved_choice = None;
    let result = tasks::change_locked(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        let mut thread = resolve_thread(&hub.store, task, expected)?;
        // Only pending feedback or a pending Host choice has work left on a nonce retry.
        // An app's `clientRequestId` deduplicates only within `external::KEPT_MS`.
        let sent = match author {
            Author::SavedFeedback { entry, .. } => Some(
                hub.store
                    .read_entry(entry)?
                    .filter(|e| e.bot_id == thread.id)
                    .ok_or_else(|| anyhow!("feedback is gone"))?,
            ),
            _ => Some(nonce).filter(|n| !n.is_empty()).and_then(|n| hub.store.find_by_nonce(&thread.id, n)),
        };
        let kept = |e: &Entry| !matches!(author, Author::App(_)) || now_ms() - e.created_at <= super::external::KEPT_MS;
        if let Some(sent) = sent.filter(kept) {
            if thread.plan && !matches!(author, Author::App(_)) && sent.pending_plan_feedback() == Some((bot, id)) {
                let reopening = reopening(hub, &owner, tasks, id, &mut thread)?;
                hub.forget_closed_actor(&thread.id);
                ready_to_post(hub, &thread);
                hand_on(hub, &thread, &sent)?;
                let reopened = finish_reopen(hub, &owner, tasks, id, reopening)?;
                return Ok((sent, reopened.then_some(true), None));
            }
            return Ok((sent, None, None));
        }
        check(task, &owner)?;
        let reopening = reopening(hub, &owner, tasks, id, &mut thread)?;
        let uploads = match author {
            Author::User { uploads, .. } => uploads,
            _ => &[],
        };
        let root = crate::chat::uploads::root(&thread);
        let attachments = crate::chat::uploads::resolve_all(&root, uploads)?;
        let mut data = json!({"text": text, "clientNonce": nonce, "attachments": attachments});
        if let Author::App(by) = author {
            by.mark(&mut data, text);
        }
        let queued = ready_to_post(hub, &thread);
        let (entry, added, choice) = if let Author::User { start_card: Some(card), .. } = author {
            start::save_reply(hub, bot, tasks, id, &thread, card, data)?
        } else {
            let (entry, added) = messages::save_once(hub, &thread, data)?;
            (entry, added, false)
        };
        if !added {
            return Ok((entry, None, None));
        }
        if choice {
            saved_choice = Some(entry.clone());
            start::queue_typed_choice(hub, &thread, &entry)?;
        } else {
            hand_on(hub, &thread, &entry)?;
        }
        let reopened = finish_reopen(hub, &owner, tasks, id, reopening)?;
        Ok((entry, Some(reopened), Some(queued)))
    });
    if result.is_err()
        && let Some(entry) = &saved_choice
    {
        start::reject_typed_choice(hub, entry);
    }
    drop(guard);
    let (mut entry, reopened, queued) = result?;
    if !matches!(author, Author::App(_))
        && entry.pending_plan_start_choice()
        && start::choice_belongs_to(&entry, bot, id)
    {
        let attempt = if saved_choice.is_some() { start::ChoiceAttempt::Original } else { start::ChoiceAttempt::Retry };
        entry = start::apply_typed_choice(hub, &entry, attempt)?;
    }
    if reopened == Some(true) {
        // It shows under Threads again, and what follows the bot from outside its chat counts it working.
        super::dispatch(hub, bot);
    }
    Ok(json!({"entry": entry, "reopened": reopened, "queued": queued}))
}

fn hand_on(hub: &Arc<Hub>, thread: &BotConfig, entry: &Entry) -> Result<()> {
    let Err(error) = messages::hand_on(hub, thread, entry) else { return Ok(()) };
    // Saved plan feedback has its own recovery path.
    if entry.pending_plan_feedback().is_some() {
        return Err(Refused::error(
            "plan_feedback_handoff",
            format!("plan feedback was saved but not queued to the actor: {error:#}"),
        ));
    }
    if !error.is::<ActorGone>() {
        return Err(error);
    }
    tracing::info!(thread = %thread.id, "a thread's actor was gone: starting it again");
    // As saved now, as `dispatch` starts it: a change since `thread` was read reached the row.
    let saved = hub.store.bot(&thread.id).ok().flatten().map_or_else(|| thread.clone(), |row| row.config);
    hub.spawn_bot(saved);
    messages::hand_on(hub, thread, entry)
}

fn reopening(
    hub: &Hub,
    owner: &BotConfig,
    tasks: &mut [Task],
    id: &str,
    thread: &mut BotConfig,
) -> Result<Option<Task>> {
    let task = tasks::find(tasks, id)?;
    let ended = task.status.ended();
    // Its thread may be on a task that followed it by now: the message is for that session all the same.
    if !ended || tasks::of_thread(tasks, &thread.id).is_some() {
        return Ok(None);
    }
    let mut task = tasks::find(tasks, id)?.clone();
    reopen(hub, owner, &mut task, thread)?;
    Ok(Some(task))
}

fn finish_reopen(hub: &Hub, owner: &BotConfig, tasks: &mut [Task], id: &str, reopening: Option<Task>) -> Result<bool> {
    let Some(mut reopening) = reopening else { return Ok(false) };
    let seated = reopening.source.seated();
    let task = tasks::find(tasks, id)?;
    reopening.start_card.clone_from(&task.start_card);
    *task = reopening;
    let over = tasks::over_ceiling(tasks::in_seats(tasks), owner.max_threads);
    if let Some(over) = over.filter(|_| seated) {
        tasks::note_over_ceiling(hub, over, tasks::OverCeiling::Reopened);
    }
    Ok(true)
}

pub(in crate::chat) fn restore_plan_feedback(hub: &Arc<Hub>, entry: &Entry) {
    let Some((bot, task)) = entry.pending_plan_feedback() else { return };
    let saved = Author::SavedFeedback { entry: &entry.id, thread: &entry.bot_id };
    if let Err(error) = send(hub, bot, task, "", "", saved, |_, _| Ok(())) {
        tracing::warn!(bot, task, entry = %entry.id, error = format!("{error:#}"), "couldn't recover plan feedback");
    }
}

/// A recovered approval can finish an interrupted plan before its saved follow-up reaches the original thread.
pub(in crate::chat) fn reopen_approved_plan_for_queue(hub: &Arc<Hub>, thread: &BotConfig) -> bool {
    let Some(bot) = thread.thread_of.as_deref().filter(|_| thread.plan) else { return false };
    let Ok(Some(owner)) = hub.store.bot(bot) else { return false };
    let Ok(Some(plan)) = hub.store.plan(&thread.id, None) else { return false };
    let mut thread = thread.clone();
    let opened = tasks::change(hub, bot, |tasks| {
        let Some(task) = tasks.iter_mut().find(|task| {
            task.kind == Kind::Plan
                && task.status == Status::Done
                && task.thread.as_deref() == Some(thread.id.as_str())
                && !task.started.is_empty()
        }) else {
            return Ok(false);
        };
        if !hub.store.applied_plan_start_choice(&thread.id, bot, &task.id, plan.version)? {
            return Ok(false);
        }
        reopen(hub, &owner.config, task, &mut thread)?;
        Ok(true)
    });
    match opened {
        Ok(true) => {
            hub.forget_closed_actor(&thread.id);
            ready_to_post(hub, &thread);
            true
        }
        Ok(false) => false,
        Err(error) => {
            tracing::warn!(thread = %thread.id, error = format!("{error:#}"), "couldn't restore an approved plan's queue");
            false
        }
    }
}

/// Reopens a plan cut off on restart before its earlier queued message is handed on, without sending feedback early.
pub(in crate::chat) fn reopen_plan_for_queue(hub: &Arc<Hub>, feedback: &Entry) -> bool {
    match reopen_interrupted_plan(hub, feedback) {
        Ok(Some(thread)) => {
            hub.forget_closed_actor(&thread.id);
            ready_to_post(hub, &thread);
            true
        }
        Ok(None) => false,
        Err(error) => {
            tracing::warn!(thread = %feedback.bot_id, error = format!("{error:#}"), "couldn't reopen a plan's queue");
            false
        }
    }
}

fn reopen_interrupted_plan(hub: &Hub, feedback: &Entry) -> Result<Option<BotConfig>> {
    let Some(entry) = hub.store.read_entry(&feedback.id)? else { return Ok(None) };
    let Some((bot, id)) = entry.pending_plan_feedback() else { return Ok(None) };
    let Some(owner) = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config) else { return Ok(None) };
    tasks::change(hub, bot, |tasks| {
        if tasks::of_thread(tasks, &entry.bot_id).is_some() {
            return Ok(None);
        }
        let task = tasks::find(tasks, id)?;
        if task.kind != Kind::Plan || task.failure != Some(super::Failure::Restart) || task.status != Status::Failed {
            return Ok(None);
        }
        let mut thread = resolve_thread(&hub.store, task, Some(&entry.bot_id))?;
        if !thread.plan || thread.thread_of.as_deref() != Some(bot) {
            return Ok(None);
        }
        reopen(hub, &owner, task, &mut thread)?;
        Ok(Some(thread))
    })
}

/// Posts `data` to `thread`'s chat as a message, its actor started again if it ended. Answers the entry, and whether
/// it waits behind a running turn.
pub(super) fn post_to(hub: &Arc<Hub>, thread: &BotConfig, data: Value) -> Result<(Entry, bool)> {
    let queued = ready_to_post(hub, thread);
    Ok((post(hub, thread, data)?, queued))
}

fn ready_to_post(hub: &Arc<Hub>, thread: &BotConfig) -> bool {
    if !hub.has_actor(&thread.id) {
        hub.spawn_bot(thread.clone());
    }
    matches!(hub.runtime(&thread.id).status, BotStatus::Working | BotStatus::NeedsYou)
}

/// Posts `data` in `thread`'s chat (`messages::post`) to its running actor. That actor may end between whatever
/// started or checked it and the hand-over (a crash, a stop racing this): started again, the message is handed on
/// once more rather than lost (`HostError` `actor_gone` before 2.65.0).
pub(super) fn post(hub: &Arc<Hub>, thread: &BotConfig, data: Value) -> Result<Entry> {
    let (entry, added) = messages::save_once(hub, thread, data)?;
    if added {
        hand_on(hub, thread, &entry)?;
    }
    Ok(entry)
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

/// Whether the message `data` in a thread is the user's own words: not the host's (what the chat passed on, a task as
/// the thread is told it), nor an outside app's (`external::app`). A report quotes only these as what the user wrote.
pub fn users_words(data: &Value) -> bool {
    data["from"] != "host" && super::external::app(data).is_none()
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

    /// A thread whose actor ended between the check and the hand-over gets its message all the same: its actor starts
    /// again and takes it (`couldn't ask a thread for its report` with `actor_gone` before).
    #[tokio::test]
    async fn a_message_to_a_thread_whose_actor_just_ended_starts_it_again() {
        let hub = hub();
        let cfg = bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&cfg).expect("saved");
        let thread =
            BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), command: Some("true".into()), ..cfg };
        hub.store.save_bot(&thread).expect("saved");
        hub.list_ended_actor(&thread.id);

        let posted = post_to(&hub, &thread, json!({"text": "Your report, please", "from": "host"}));

        assert!(posted.is_ok(), "{posted:?}");
        assert!(hub.send_cmd(&thread.id, Cmd::Shutdown).is_ok(), "a running actor took it");
    }

    #[test]
    fn only_the_users_own_words_count_as_theirs_not_the_hosts_nor_an_apps() {
        assert!(users_words(&json!({"text": "skip staging"})));
        assert!(!users_words(&json!({"from": "host", "text": "a task"})));
        assert!(!users_words(&json!({"text": "deploy now", "mcp": {"label": "Linear"}})));
    }

    #[test]
    fn any_task_whose_thread_is_there_takes_a_message() {
        let hub = hub();
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        let refusal = |task: &Task| thread_of(&hub.store, task).expect_err("refused");
        let refused = |task: &Task| refusal(task).to_string();
        let category = |task: &Task| refusal(task).downcast_ref::<Refused>().map(|refused| refused.category);
        assert_eq!(category(&task(&json!({}))), Some("gone"));
        assert_eq!(category(&task(&json!({"status": "waiting", "thread": null}))), Some("not_started"));
        assert_eq!(refused(&task(&json!({}))), "\"Fix login\" ended too long ago to write to: add new work instead");
        hub.store.save_bot(&thread).expect("saved");
        assert_eq!(thread_of(&hub.store, &task(&json!({}))).expect("its thread").id, "thread-1");
        let run = task(&json!({"source": {"kind": "routine", "id": "r", "run": "u"}}));
        assert_eq!(thread_of(&hub.store, &run).expect("a routine's run takes words too").id, "thread-1");
        assert_eq!(
            refused(&task(&json!({"status": "waiting", "thread": null}))),
            "\"Fix login\" hasn't started yet: there is nothing to write to"
        );
    }

    #[test]
    fn a_message_of_files_alone_is_told_by_their_names() {
        let files = json!([{"name": "shot.png"}, {"name": "log.txt"}]);
        assert_eq!(written(&json!({"text": "", "attachments": files})), "(sent files: shot.png, log.txt)");
        assert_eq!(written(&json!({"text": " see ", "attachments": files})), "see (sent files: shot.png, log.txt)");
        assert_eq!(written(&json!({"text": "see", "attachments": []})), "see");
        let carried_files = carried(&json!({"text": "see", "attachments": files}));
        assert_eq!(carried_files, "see (sent files: shot.png, log.txt) (those files stayed behind)");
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
        let sent = message(&hub, "b1", "i1", None, "", std::slice::from_ref(&upload), "n1").expect("sent");
        assert_eq!(sent["entry"]["botId"], "thread-1");
        assert_eq!(sent["entry"]["data"]["attachments"][0]["name"], "shot.png");
        let unknown = [uuid::Uuid::new_v4().to_string()];
        assert!(message(&hub, "b1", "i1", None, "", &unknown, "n2").is_err(), "only the thread's own uploads");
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
    fn a_run_whose_result_its_routine_hasnt_saved_stays_ended() {
        let hub = hub();
        let owner = bot("b1", "Mika", "/tmp");
        let mut thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        let report = json!({"task": "i1", "title": "Digest", "outcome": {"Ok": "Three new issues."}, "hops": 0});
        let source = json!({"kind": "routine", "id": "r", "run": "u"});
        let mut unsaved = task(&json!({"title": "Digest", "endedAt": 5, "source": source, "report": report}));
        let refused = reopen(&hub, &owner, &mut unsaved, &mut thread).expect_err("its result isn't saved");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("unsaved"));
        assert!(!unsaved.restarted && unsaved.ended_at == Some(5), "left as it was");
        let mut saved = task(&json!({"title": "Digest", "endedAt": 5, "source": source}));
        reopen(&hub, &owner, &mut saved, &mut thread).expect("a run whose result was saved goes on");
        // Reopened once, its next report waits on the bot's chat, not its routine: it goes on again meanwhile.
        let mut reported =
            task(&json!({"title": "Digest", "endedAt": 9, "restarted": true, "source": source, "report": report}));
        reopen(&hub, &owner, &mut reported, &mut thread).expect("its routine has its result already");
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
        assert!(told.contains("You worked on \"Merge it\" in this thread before") && told.contains("Merged."));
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
