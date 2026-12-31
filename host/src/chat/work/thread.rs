//! Talking to a thread: the user writes to the thread that works, or worked, one of the bot's own tasks, as to a
//! chat. The thread is a bot with an actor, so the message is a message in the thread's own chat: it waits behind a
//! running turn, can be sent now or removed, and starts a turn when none runs. A task that ended is reopened by
//! the first message and answers there. A routine's run takes words as any thread does: what the
//! user wrote while it ran is noted in the run's result, and once that result is posted a reopened run answers in
//! its thread alone (`sources::deliver`). The bot's chat changes its task in `update`, with the pieces here.

use super::external::Asked;
use super::later::{self, By, note};
use super::tasks::{self, Source, Status, Task};
use super::tell::{KEPT, passed_on};
use super::{prompts, worktree};
use crate::LockExt;
use crate::chat::decision;
use crate::hub::{BotStatus, Hub};
use crate::store::{BotConfig, Entry, EntryKind, Lane, Store, now_ms};
use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// What a task keeps of the user's words for its next report at most.
const TOLD_KEPT: usize = 20;

/// A message a thread didn't take, with why for analytics (`category`).
pub use crate::analytics::Refused;

/// The thread that takes the user's messages for `task`, or why it takes none.
pub(super) fn thread_of(store: &Store, task: &Task) -> Result<BotConfig> {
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
pub(super) fn waiting(store: &Store, thread: &str) -> Vec<Entry> {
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

/// `task`'s thread is closed for the task to start again (it gave way): what the user wrote to
/// its thread and no turn took yet goes with the task, as what they said since.
pub(super) fn carry(store: &Store, task: &mut Task, thread: &str) {
    // What the host wrote there isn't the user's: what its chat passed on is with the task already (`update`), and a
    // thread's new session isn't asked for the report the old one owed.
    // ponytail: a waiting message's files stay behind (only their names go); move them to the new thread if users
    // miss them.
    for entry in waiting(store, thread).into_iter().filter(|e| e.data["from"] != "host") {
        note(task, By::User, &carried(store, &entry.data));
    }
}

/// A waiting message as the task that starts again keeps it: its words, the names of the files left behind, and for the
/// answer to a card, what that asked, which the new session doesn't know.
// interface-text-ok: the new session reads it, among the user's own words
fn carried(store: &Store, data: &Value) -> String {
    let left = data["attachments"].as_array().is_some_and(|a| !a.is_empty());
    let asked = decision::answered_card(store, data)
        .and_then(|card| Some(format!(" (answers your card: {})", card.data["question"].as_str()?)));
    let files = if left { " (those files stayed behind)" } else { "" };
    format!("{}{}{files}", written(data), asked.unwrap_or_default())
}

/// The answers to cards that waited in `thread` went with its task ([`carry`]), whose cards stay answered: the Stop that
/// closes the thread now finds none to drop.
pub(super) fn answers_left(hub: &Hub, thread: &str) {
    for mut answer in waiting(&hub.store, thread) {
        if decision::answered_card(&hub.store, &answer.data).is_some() {
            answer.data["status"] = json!(crate::chat::team::RequestStatus::Cancelled);
            hub.set_entry(&answer.id, &answer.data);
            decision::answer_waits(hub, &answer.data, None);
        }
    }
}

/// One message the user wrote to a thread, as its task keeps it: the words, and the names of the files sent with them.
// interface-text-ok: its thread reads it, among the user's own words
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

/// `task`, which ended, is to go on in the thread it had: it waits for a place as new work does, and keeps what it
/// came to until it works. Its worktree, if it was kept, is its folder again.
pub(super) fn take_up(hub: &Hub, owner: &BotConfig, task: &mut Task, thread: &mut BotConfig) -> Result<()> {
    // A run whose result its routine couldn't save yet (`sources::deliver` failed; the next host start tries again)
    // stays ended: reopened, what followed would take that result's place and its routine would never see it end.
    // Once reopened (`sources::run_over`) its report goes to the bot's chat as the bot's own work's does.
    if task.source.is_routine() && !super::sources::run_over(task) && task.report.is_some() {
        let why = format!("\"{}\"'s result isn't saved yet: write to it once Codync has restarted", task.title);
        return Err(Refused::error("unsaved", why));
    }
    folder_again(hub, owner, task, thread)?;
    // None for one that was stopped or failed: what it was before that is no state to go back to.
    task.prior_done = (task.status == Status::Done)
        .then(|| tasks::PriorDone { result: task.result.clone(), ended_at: task.ended_at });
    task.said = task.result.take().or(task.said.take());
    task.status = Status::Waiting;
    task.ended_at = None;
    task.failure = None;
    task.stopped_by = None;
    task.past_limit = false;
    task.usage_held = false;
    task.new_round();
    Ok(())
}

/// `task` works in the worktree it kept, and `thread` in a folder that is there.
pub(super) fn folder_again(hub: &Hub, owner: &BotConfig, task: &mut Task, thread: &mut BotConfig) -> Result<()> {
    // A worktree being looked over (`Settling`: its task just ended) is in use again too, and `settle_then` re-checks
    // under the box lock before touching disk so it leaves a reclaimed folder alone.
    if let Some(kept) = task.worktree.as_mut().filter(|w| worktree::usable(w)) {
        kept.left = worktree::Left::InUse;
        return Ok(());
    }
    let leaves = task.worktree.as_ref().is_some_and(|w| w.leaves(&thread.cwd));
    back_to_folder(hub, task.folder(owner), thread, leaves)
}

/// `task` works again in its thread, timed from now. A restart that cuts this turn off ends it: the work was done once,
/// and isn't done again from its brief. One that only waited for a place goes on as it was.
pub(super) fn start_again(task: &mut Task) {
    task.status = Status::Working;
    // Until it has the words it goes on with ([`give`]), a host that stops leaves it to wait for them as it did.
    if task.paused {
        return;
    }
    task.restarted = true;
    task.started_at = Some(now_ms());
}

/// A task that ended works again at once, in the thread it had ([`take_up`]): under Threads, counted against the bot's
/// threads at once even past the ceiling (the user asked).
pub(super) fn reopen(hub: &Hub, owner: &BotConfig, task: &mut Task, thread: &mut BotConfig) -> Result<()> {
    if task.status.ended() {
        take_up(hub, owner, task, thread)?;
        // What waited for it when it was stopped was stopped with it: the message is what it goes on with.
        later::drop_waiting(task);
    } else {
        folder_again(hub, owner, task, thread)?;
    }
    start_again(task);
    Ok(())
}

/// Gives `thread` what was said about `task` and waits for it, as one message however much that is.
pub(super) fn give(hub: &Arc<Hub>, task: &mut Task, thread: &BotConfig) -> Result<()> {
    task.paused = false;
    let words = later::waiting(task);
    if words.is_empty() {
        return Ok(());
    }
    let text = words.iter().map(|later| later.text.as_str()).collect::<Vec<_>>().join("\n\n");
    // A thread an app started is told by that app alone (`tasks::Task::seen_by_bot`).
    let data = if let Some(started_by) = &task.started_by {
        let held = later::held_at(&words);
        let by = held.as_ref().unwrap_or(started_by);
        let mut data = json!({"text": text});
        by.mark(&mut data, &text);
        data
    } else {
        let mut data = passed_on(&text);
        // The user's own a new session is told apart (`later::before`), so they don't count.
        data[KEPT] = words.iter().filter(|later| later.by != By::User).count().into();
        super::outcome::from_bot(hub, thread, task, &mut data)?;
        data
    };
    let (entry, _) = post_to(hub, thread, data)?;
    later::given(task, &entry.id);
    for asked in task.asked.iter_mut().filter(|asked| asked.entry.is_empty()) {
        asked.entry.clone_from(&entry.id);
    }
    Ok(())
}

/// Moves `thread` to `folder` (its task's, the one a thread without a worktree works in) when the one it works in is
/// gone (its worktree had nothing in it and went, or its thread removed it), or is a worktree on its way out
/// (`leaves`, [`worktree::Worktree::leaves`]), whose folder may still be there.
pub(super) fn back_to_folder(hub: &Hub, folder: String, thread: &mut BotConfig, leaves: bool) -> Result<()> {
    if !leaves && Path::new(&thread.cwd).is_dir() {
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
    /// The outside app that started the thread (`external`), with no files: its words are marked as its own, and `asked`
    /// is answered with what the thread ends with.
    App { by: &'a super::external::StartedBy, asked: Option<&'a Asked> },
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
        let mut thread = thread_of(&hub.store, task)?;
        // A message sent already is answered as it was, before `check`: it sends nothing, so no limit applies. An
        // app's `clientRequestId` answers for its days only (`external::KEPT_MS`): past them it is a new message.
        let sent = Some(nonce).filter(|n| !n.is_empty()).and_then(|n| hub.store.find_by_nonce(&thread.id, n));
        let kept =
            |e: &Entry| !matches!(author, Author::App { .. }) || now_ms() - e.created_at <= super::external::KEPT_MS;
        if let Some(sent) = sent.filter(kept) {
            return Ok((sent, None, None));
        }
        check(task, &owner)?;
        let uploads = match author {
            Author::User { uploads } => uploads,
            Author::App { .. } => &[],
        };
        let root = crate::chat::uploads::root(&thread);
        let attachments = crate::chat::uploads::resolve_all(&root, uploads)?;
        let ended = task.status.ended();
        let reopened = works_again(hub, &owner, tasks, id, &mut thread)?;
        let task = tasks::find(tasks, id)?;
        if reopened && ended && matches!(author, Author::User { .. }) && !task.source.is_user() {
            task.reply_to = tasks::ReplyTo::Thread;
        }
        let mut data = json!({"text": text, "clientNonce": nonce, "attachments": attachments});
        if let Author::App { by, .. } = author {
            by.mark(&mut data, text);
        }
        let (entry, queued) = post_to(hub, &thread, data)?;
        if let Author::App { by, asked } = author {
            let task = tasks::find(tasks, id)?;
            later::note_sent(task, by, text, &entry.id);
            task.asked.extend(asked.map(|asked| Asked { entry: entry.id.clone(), ..asked.clone() }));
        }
        Ok((entry, Some(reopened), Some(queued)))
    })?;
    if reopened == Some(true) {
        // It shows under Threads again, and what follows the bot from outside its chat counts it working.
        super::dispatch(hub, bot);
    }
    Ok(json!({"entry": entry, "reopened": reopened, "queued": queued}))
}

/// `thread` goes on by itself with Codync's own message `id` (`data`), once: what it asked the user for is set up
/// (`market::requests`). Its turn ended as it asked, and most often its task with it, which then works again.
pub fn resume(hub: &Arc<Hub>, thread: &BotConfig, id: &str, data: Value) -> Result<()> {
    let owner = super::steer::config(hub, thread.owner())?;
    let mut thread = thread.clone();
    // Under the box's lock to the end, as in [`send`].
    let reopened = tasks::change(hub, &owner.id, |tasks| {
        let its = tasks.iter().filter(|task| task.thread.as_deref() == Some(&thread.id));
        // The one it works on or waits with, else the last it worked on.
        let task = its.max_by_key(|task| (!task.status.ended(), task.ended_at)).map(|task| task.id.clone());
        let task = task.ok_or_else(|| anyhow!("unknown thread"))?;
        let reopened = works_again(hub, &owner, tasks, &task, &mut thread)?;
        post_once(hub, &thread, id, data)?;
        Ok(reopened)
    })?;
    if reopened {
        super::dispatch(hub, &owner.id);
    }
    Ok(())
}

/// `thread` works on `owner`'s task `id` again if that ended or waits for a place, past the bot's ceiling too, for a
/// message on its way there. Whether it was taken up: not where the thread is on a task that followed it by now, whose
/// session the message is for all the same.
fn works_again(
    hub: &Arc<Hub>,
    owner: &BotConfig,
    tasks: &mut [Task],
    id: &str,
    thread: &mut BotConfig,
) -> Result<bool> {
    let on_another = tasks::of_thread(tasks, &thread.id).is_some();
    let task = tasks::find(tasks, id)?;
    let waits = task.waits_in_thread();
    if on_another || !(waits || task.status.ended()) {
        return Ok(false);
    }
    reopen(hub, owner, task, thread)?;
    if waits {
        hub.work.answering(&thread.id, task.hops);
        give(hub, task, thread)?;
    }
    // A thread the user started takes no seat.
    let seated = task.source.seated();
    let over = tasks::over_ceiling(super::dispatch::in_seats(hub, tasks, None), owner.max_threads);
    if let Some(over) = over.filter(|_| seated) {
        tasks::note_over_ceiling(hub, over, tasks::OverCeiling::Reopened);
    }
    Ok(true)
}

/// Posts `data` to `thread`'s chat as a message, its actor started again if it ended. Answers the entry, and whether
/// it waits behind a running turn.
pub(super) fn post_to(hub: &Arc<Hub>, thread: &BotConfig, data: Value) -> Result<(Entry, bool)> {
    if !hub.has_actor(&thread.id) {
        hub.spawn_bot(thread.clone());
    }
    let queued = matches!(hub.runtime(&thread.id).status, BotStatus::Working | BotStatus::NeedsYou);
    Ok((post(hub, thread, data)?, queued))
}

/// [`post_to`] with an entry of `id`, which is there once however often this is called. Answers whether it waits behind
/// a running turn.
pub(super) fn post_once(hub: &Arc<Hub>, thread: &BotConfig, id: &str, mut data: Value) -> Result<bool> {
    if !hub.has_actor(&thread.id) {
        hub.spawn_bot(thread.clone());
    }
    let queued = matches!(hub.runtime(&thread.id).status, BotStatus::Working | BotStatus::NeedsYou);
    data["status"] = "queued".into();
    let turn = hub.store.max_turn(&thread.id) + 1;
    let (entry, added) = hub.add_entry_once(id, &Lane::main(&thread.id), EntryKind::User, turn, &data)?;
    if added {
        hand(hub, thread, &entry)?;
    }
    Ok(queued && added)
}

/// Posts `data` in `thread`'s chat (`messages::post`) to its running actor. That actor may end between whatever
/// started or checked it and the hand-over (a crash, a stop racing this): started again, the message is handed on
/// once more rather than lost (`HostError` `actor_gone` before 2.65.0).
pub(super) fn post(hub: &Arc<Hub>, thread: &BotConfig, data: Value) -> Result<Entry> {
    let entry = crate::chat::messages::save(hub, thread, data)?;
    hand(hub, thread, &entry)?;
    Ok(entry)
}

/// `entry`, saved in `thread`'s chat, goes to its actor ([`post`]).
fn hand(hub: &Arc<Hub>, thread: &BotConfig, entry: &Entry) -> Result<()> {
    if let Err(error) = crate::chat::messages::hand_on(hub, thread, entry) {
        if !error.is::<crate::hub::ActorGone>() {
            return Err(error);
        }
        tracing::info!(thread = %thread.id, "a thread's actor was gone: starting it again");
        // As saved now, as `dispatch` starts it: a change since `thread` was read reached the row.
        let saved = hub.store.bot(&thread.id).ok().flatten().map_or_else(|| thread.clone(), |row| row.config);
        hub.spawn_bot(saved);
        crate::chat::messages::hand_on(hub, thread, entry)?;
    }
    Ok(())
}

/// A press on `option` is on its way to `card`, the question of a plan at rest: its turn ended, so its actor stopped.
/// The plan works again, as a message would have it, and its actor finds the card open (`Actor::reopen_card`) to take
/// the press. Any other card is left as it is: the actor that asked waits on it.
pub fn reopen_for_answer(hub: &Arc<Hub>, card: &Entry, option: &str) -> Result<()> {
    let bot = |id: &str| Ok::<_, anyhow::Error>(hub.store.bot(id)?.filter(|row| !row.deleted).map(|row| row.config));
    let Some(mut thread) = bot(&card.bot_id)?.filter(|cfg| cfg.plan) else { return Ok(()) };
    let owner = bot(thread.owner())?.ok_or_else(|| anyhow!("unknown bot"))?;
    ensure!(decision::answer_card(card, option, false).is_some(), "no such option on that card");
    // Under the box's lock, as a message's check and start is (`send`), so the dispatcher can't stop it in between.
    let reopened = tasks::change(hub, &owner.id, |tasks| {
        let rests = |task: &&mut Task| {
            task.thread.as_deref() == Some(&thread.id) && (task.status.ended() || task.waits_in_thread())
        };
        let Some(task) = tasks.iter_mut().find(rests) else { return Ok(false) };
        reopen(hub, &owner, task, &mut thread)?;
        give(hub, task, &thread)?;
        if !hub.has_actor(&thread.id) {
            hub.spawn_bot(thread.clone());
        }
        Ok(true)
    })?;
    if reopened {
        super::dispatch(hub, &owner.id);
    }
    Ok(())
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
                note(task, By::User, words);
            }
            if task.reply_to != tasks::ReplyTo::Thread {
                task.told.push(words.to_owned());
            }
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
            if task.told.last().is_some_and(|last| last == words) {
                task.told.pop();
            }
            later::take_back(task, words);
        }
    });
}

/// The user took the messages `gone` out of thread `cfg`: whatever becomes of the work they were about, ended or not, it
/// is told them no more.
pub fn taken_out(hub: &Hub, cfg: &BotConfig, gone: impl Fn(&str) -> bool) {
    let Some(bot) = cfg.thread_of.as_deref() else { return };
    let taken = tasks::change(hub, bot, |tasks| {
        for task in tasks.iter_mut() {
            later::taken_out(task, &gone);
        }
        Ok(())
    });
    if let Err(error) = taken {
        tracing::warn!(thread = %cfg.id, error = format!("{error:#}"), "couldn't let a task's words go");
    }
}

/// The agent heard the turn that has `entries`, at the level that holds it: what an app wrote there is read
/// ([`later::READ`]).
pub fn read_apps_words(hub: &Hub, entries: &[String]) {
    for id in entries {
        if let Some(mut entry) = hub.store.entry(id).filter(|entry| entry.data["mcp"].is_object()) {
            entry.data[later::READ] = true.into();
            hub.set_entry(id, &entry.data);
        }
    }
}

/// What a new session of thread `cfg` is told before `writer`'s message, when the session that did its task can't
/// be picked up: the task, what was said about it and what it reported. `now`: the messages the turn takes, what was
/// written there among them ([`later::heard_before`]).
pub fn picked_up(store: &Store, cfg: &BotConfig, writer: prompts::Writer, now: &[String]) -> Option<String> {
    let mut task = super::task_of(store, cfg)?;
    if matches!(writer, prompts::Writer::Direct { .. }) {
        task = later::heard_before(task, now, |id| store.entry(id).map(|e| e.data));
    }
    Some(prompts::picked_up(&task, writer))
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
        let cfg = bot("b1", "Mika", "/nowhere");
        hub.store.save_bot(&cfg).expect("saved");
        let thread =
            BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), command: Some("true".into()), ..cfg };
        hub.store.save_bot(&thread).expect("saved");
        hub.list_ended_actor(&thread.id);

        let posted = post_to(&hub, &thread, json!({"text": "Your report, please", "from": "host"}));

        assert!(posted.is_ok(), "{posted:?}");
        assert!(hub.send_cmd(&thread.id, crate::agent::bot::Cmd::Shutdown).is_ok(), "a running actor took it");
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
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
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
        let hub = hub();
        let carried_files = carried(&hub.store, &json!({"text": "see", "attachments": files}));
        assert_eq!(carried_files, "see (sent files: shot.png, log.txt) (those files stayed behind)");
        assert_eq!(carried(&hub.store, &json!({"text": "see"})), "see");
    }

    #[tokio::test]
    async fn files_sent_to_a_thread_are_its_own_uploads() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/nowhere")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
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

    #[test]
    fn a_reopened_task_works_again_and_keeps_what_it_reported() {
        let hub = hub();
        let owner = bot("b1", "Mika", "/nowhere");
        let mut thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere/it/went") };
        let mut task = task(&json!({"result": "All green.", "endedAt": 5, "startedAt": 1, "progress": "half"}));
        reopen(&hub, &owner, &mut task, &mut thread).expect("reopened");
        assert_eq!((task.status, task.ended_at, task.result.as_deref()), (Status::Working, None, None));
        assert!(task.progress.is_none() && task.settling.is_none(), "a new round owes nothing yet");
        assert!(task.restarted, "cut off now, it ends: it isn't done again from its brief");
        assert_eq!(task.said.as_deref(), Some("All green."));
        assert!(task.started_at.is_some_and(|at| at > 1), "timed from now");
        assert_eq!(thread.cwd, "/nowhere", "a folder that went is the bot's again");
    }

    #[test]
    fn a_run_whose_result_its_routine_hasnt_saved_stays_ended() {
        let hub = hub();
        let owner = bot("b1", "Mika", "/nowhere");
        let mut thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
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
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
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
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let words: Vec<String> = (0..=TOLD_KEPT).map(|n| format!(" word {n} ")).collect();
        heard(&hub, &cfg, &words);
        let task = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(task.told.len(), TOLD_KEPT, "the newest are kept");
        assert_eq!((task.told[0].as_str(), later::by(&task, &By::User)[0].as_str()), ("word 1", "word 0"));
    }

    #[test]
    fn words_that_went_back_to_wait_are_the_tasks_once() {
        let hub = hub();
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
        crate::chat::work::put_working_for_test(&hub.store, "b1", "thread-1");
        let words = |said: &[&str]| said.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        heard(&hub, &cfg, &words(&["earlier"]));
        // Two messages joined a turn its agent dropped: their own turn hears them again.
        heard(&hub, &cfg, &words(&["one", "two"]));
        unhear(&hub, &cfg, &words(&["one", "two"]));
        heard(&hub, &cfg, &words(&["one", "two"]));
        let task = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(task.told, words(&["earlier", "one", "two"]));
        assert_eq!(later::by(&task, &By::User), words(&["earlier", "one", "two"]));
    }

    #[test]
    fn a_user_started_threads_opening_message_is_not_said_about_it_again() {
        let hub = hub();
        let cfg = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/nowhere") };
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
        assert!(after_first.later.is_empty(), "opening message already lives in task.brief");
        assert_eq!(after_first.told, ["Fix login"], "its report still quotes it");
        // A retried turn hears the opening message again, still as the thread's first.
        let again = ["Fix login".to_owned()];
        let retried =
            prompts::picked_up(&after_first, prompts::Writer::Direct { by: prompts::WrittenBy::User, written: &again });
        assert!(retried.contains("the user opened this thread"), "{retried}");
        // The thread's next message, in a new session, is not taken for its opening one.
        let written = ["continue".to_owned()];
        let next = prompts::picked_up(
            &after_first,
            prompts::Writer::Direct { by: prompts::WrittenBy::User, written: &written },
        );
        assert!(next.contains("You worked on \"Fix login\" before"), "{next}");
        heard(&hub, &cfg, &["Also check logout".to_owned()]);
        let after_second = tasks::load(&hub.store, "b1").remove(0);
        assert_eq!(later::by(&after_second, &By::User), ["Also check logout"]);
    }
}
