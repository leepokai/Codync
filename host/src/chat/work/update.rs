//! New words for work that exists (`update_task`, and `thread_update` for an outside party's own threads): the one way,
//! beside what the user types in it, that a thread's work changes. What they do depends on the task alone
//! ([`Updated`]). Whoever asked for them is brought the round's report as whoever handed the work out is
//! (`Task::asked_from`).

use super::external::{Asked, StartedBy, Target};
use super::later::{By, note, note_waiting, note_waiting_of};
use super::tasks::{self, AskedFrom, Kind, Party, ReplyTo, Status, Task, TaskChat};
use super::tell::{followed_by, passed_on};
use super::thread::{self, Author, Refused, bots_own, post_to, take_up, thread_of};
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::group::chats;
use crate::chat::rounds;
use crate::chat::team::{conclusion, conversation};
use crate::hub::Hub;
use crate::store::rounds::{Question, Via};
use crate::store::{BotConfig, now_ms};
use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

/// What words did for the task they came to: `work_updated`'s `state`.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) enum Updated {
    /// It hadn't started, or was stopped before it did: they are part of what its thread is told as it does.
    Waiting,
    /// Its thread reads them at its next step, in the session it works in.
    Working,
    /// It had ended: its thread takes the work up again once there is room, in the session that did it, and reports
    /// again.
    Ended,
}

/// Words from `chat`, one of `owner`'s chats, for one of its tasks.
pub(super) struct Update<'a> {
    pub chat: &'a str,
    pub text: &'a str,
    /// Where the turn that calls it is, and the question it answers.
    pub from: AskedFrom,
    /// The user had it said there: the rounds without them count from here.
    pub by_user: bool,
}

/// Gives `owner`'s task `id` the words `update`. Answers the task they went to, which is the one that followed it when
/// that has its thread now, and what they did.
pub(super) fn update(hub: &Arc<Hub>, owner: &BotConfig, id: &str, update: &Update) -> Result<(Task, Updated)> {
    let bot = owner.id.as_str();
    let id = &out_of_archive(hub, owner, id, update)?;
    // What came home of the thread's talks goes first: the words may rest on it.
    if let Some(thread) = tasks::thread_of_task(&hub.store, bot, id) {
        conclusion::before_words(hub, &thread);
    }
    // Whether it had ended, and waits for a seat again.
    let (mut again, mut waits_on_itself) = (false, false);
    let (task, updated, steer) = tasks::change(hub, bot, |tasks| {
        let last = tasks::last(tasks);
        let named = tasks::find(tasks, id)?.clone();
        may_change(&named)?;
        let next = followed_by(tasks, &named);
        let now = next.unwrap_or_else(|| id.clone());
        waits_on_itself = keeps_waiting(hub, tasks, &now, update.from.question.as_deref());
        // Only waiting for an answer, with its place taken since: it is given the words as it goes on, once one is free.
        super::dispatch::back_in_line(hub, owner, tasks, &now);
        let task = tasks::find(tasks, &now)?;
        again = task.status.ended();
        let from = asked_from(hub, bot, task, &update.from, waits_on_itself);
        let (updated, steer) = match task.status {
            Status::Waiting => {
                note_waiting(task, By::Bot, update.text);
                asks_too(task, from);
                (Updated::Waiting, None)
            }
            // One that waits on the user (never saved so) works all the same.
            Status::Working | Status::NeedsYou => {
                let thread = thread_of(&hub.store, task)?;
                asks_too(task, from);
                let mut data = passed_on(update.text);
                super::outcome::from_bot(hub, &thread, task, &mut data)?;
                let (entry, queued) = post_to(hub, &thread, data)?;
                note(task, By::Bot, update.text);
                (Updated::Working, queued.then_some((thread.id, entry.id)))
            }
            // It ended before it had a thread (stopped while it waited): it waits again, as it did.
            Status::Done | Status::Failed | Status::Stopped if task.thread.is_none() => {
                task.hops = next_hop(hub, owner, update.chat)?;
                task.start_over(last);
                task.asked_from = vec![from];
                note_waiting(task, By::Bot, update.text);
                (Updated::Waiting, None)
            }
            Status::Done | Status::Failed | Status::Stopped => {
                let mut thread = thread_of(&hub.store, task)?;
                let hops = next_hop(hub, owner, update.chat)?;
                take_up(hub, owner, task, &mut thread)?;
                task.order = last;
                task.hops = hops;
                task.reply_to = ReplyTo::Source;
                task.asked_from = vec![from];
                note_waiting(task, By::Bot, update.text);
                (Updated::Ended, None)
            }
        };
        if update.by_user {
            task.hops = 1;
            if let Some(thread) = task.thread.as_deref().filter(|_| task.status == Status::Working) {
                hub.work.answering(thread, 1);
            }
        }
        Ok((task.clone(), updated, steer))
    })?;
    // Its own question: these words are what it hears of it.
    if let Some(question) = asked_itself(hub, &task, update.from.question.as_deref()) {
        rounds::answered_in_words(hub, &question);
    }
    if let Some((thread, entry_id)) = steer {
        hub.send_cmd(&thread, Cmd::Steer { entry_id })?;
    }
    if again {
        super::dispatch(hub, bot);
    }
    Ok((task, updated))
}

/// `from` is brought `task`'s report too. Where the user talked to its thread since its last one, it owes one again from
/// here on.
fn asks_too(task: &mut Task, from: AskedFrom) {
    if task.reply_to == ReplyTo::Thread {
        task.reply_to = ReplyTo::Source;
        task.asked_from = vec![from];
    } else {
        task.asked_too(from);
    }
}

/// `from` as `task` of `bot` keeps it. The bot's fork on its page with the task's own thread stands where the bot's chat
/// does, whose report that page is brought too. `waits_on_itself`: its question isn't kept waiting ([`keeps_waiting`]).
fn asked_from(hub: &Hub, bot: &str, task: &Task, from: &AskedFrom, waits_on_itself: bool) -> AskedFrom {
    let mut place = from.clone();
    if waits_on_itself {
        place.question = None;
    }
    let Some(thread) = task.thread.as_deref() else { return place };
    let page = place.chat.group().and_then(|page| conversation::get(&hub.store, &page.id));
    if page.is_some_and(|page| [bot, thread].iter().all(|side| page.members.iter().any(|member| member == side))) {
        place.chat = TaskChat::Own;
    }
    place
}

/// Question `id`, when the thread of `task` asked it itself.
fn asked_itself(hub: &Hub, task: &Task, id: Option<&str>) -> Option<String> {
    let question = hub.store.question(id?).ok().flatten().filter(Question::waits)?;
    (task.thread.as_deref() == Some(&question.asker)).then_some(question.id)
}

/// Whether question `id` would wait for itself if it waited for task `task` of `tasks`: whoever asked it, or what it was
/// asked for, is a thread that task needs. It goes on there, or after what that thread does, which goes on once it has its
/// answer.
pub(super) fn keeps_waiting(hub: &Hub, tasks: &[Task], task: &str, id: Option<&str>) -> bool {
    let mut needs = HashSet::new();
    let mut next = Some(task.to_owned());
    while let Some(on) = next.take().and_then(|id| tasks.iter().find(|task| task.id == id)) {
        needs.extend(on.thread.as_deref());
        next = on.after.clone().filter(|_| !on.status.ended() && on.thread.is_none());
    }
    let mut asked = id.map(str::to_owned);
    let mut seen = HashSet::new();
    while let Some(id) = asked.take().filter(|id| seen.insert(id.clone())) {
        let Some(question) = hub.store.question(&id).ok().flatten() else { break };
        if needs.contains(question.asker.as_str()) {
            return true;
        }
        asked = question.serves;
    }
    false
}

/// Whether the bot may give `task` new words: not the user's own thread, nor work the user stopped, nor a routine's run
/// that ended, whose next run is its next.
fn may_change(task: &Task) -> Result<()> {
    bots_own(task)?;
    let title = &task.title;
    if task.status == Status::Stopped && task.stopper() != Party::Bot {
        let why = format!(
            "the user stopped \"{title}\", so only they start it again: tell them what you would change, or add new \
             work if that is something else"
        );
        return Err(Refused::error("stopped", why));
    }
    if task.status.ended() && task.source.is_routine() {
        let why = format!("\"{title}\" is a routine's run that ended: its routine runs again by itself");
        return Err(Refused::error("ended", why));
    }
    Ok(())
}

/// The task `update` goes to for `owner`'s task `id`. One that ended over a week ago is in the archive: when its thread
/// has a task that followed it now, that one is told; else it comes back to the box only once it may go on, so a refused
/// call leaves it there.
fn out_of_archive(hub: &Hub, owner: &BotConfig, id: &str, update: &Update) -> Result<String> {
    let Some(archived) = super::archive::task(&hub.store, &owner.id, id) else { return Ok(id.to_owned()) };
    may_change(&archived)?;
    if let Some(next) = followed_by(&tasks::load(&hub.store, &owner.id), &archived) {
        return Ok(next);
    }
    next_hop(hub, owner, update.chat)?;
    super::archive::bring_back(hub, &owner.id, id)?;
    Ok(id.to_owned())
}

/// How far into its chain the work that `chat`'s running turn has go on is, unless a brake of the bot's holds it. A pause
/// near the usage limit tells the user where the chain runs: in the conversation, for a fork's turn.
fn next_hop(hub: &Hub, owner: &BotConfig, chat: &str) -> Result<u8> {
    super::next_hop(hub, owner, chats::group_id(chat).unwrap_or(chat), chat).map_err(|brake| match brake {
        super::Brake::Usage(why) => Refused::error("usage", why.to_owned()),
        super::Brake::Rounds(why) => Refused::error("rounds", why),
    })
}

/// App `by` gives its thread, `bot`'s task `id`, the words `text`: with a task that has no thread yet, else a message
/// there ([`thread::send`]), read at its next step. `check` sees the task under the box's lock first.
pub fn by_app(
    hub: &Arc<Hub>,
    bot: &str,
    id: &str,
    (text, nonce): (&str, &str),
    (by, asked): (&StartedBy, Option<&Asked>),
    check: impl Fn(&Target) -> Result<()>,
) -> Result<Value> {
    let looked = |task: &Task, _: &BotConfig| check(&super::external::target_of(hub, bot, task));
    let owner = super::steer::config(hub, bot)?;
    super::archive::bring_back_if(hub, bot, id, |archived| looked(archived, &owner))?;
    let waits = tasks::change(hub, bot, |tasks| {
        let last = tasks::last(tasks);
        let without =
            |t: &&mut Task| t.id == id && t.thread.is_none() && (t.status == Status::Waiting || t.status.ended());
        let Some(task) = tasks.iter_mut().find(without) else { return Ok(false) };
        looked(task, &owner)?;
        if task.status.ended() {
            task.start_over(last);
        }
        note_waiting_of(task, by, text);
        task.asked.extend(asked.cloned());
        Ok(true)
    })?;
    if waits {
        super::dispatch(hub, bot);
        return Ok(done(hub, Updated::Waiting, None));
    }
    let mut sent = thread::send(hub, bot, id, text, nonce, Author::App { by, asked }, looked)?;
    // A message its thread holds already (the same nonce) changes nothing more.
    if sent["reopened"].is_null() {
        sent["replayed"] = true.into();
        return Ok(sent);
    }
    let reopened = sent["reopened"] == true;
    if sent["queued"] == true
        && let Some(entry) = sent["entry"]["id"].as_str()
    {
        hub.send_cmd(&thread::thread(hub, bot, id)?, Cmd::Steer { entry_id: entry.to_owned() })?;
    }
    Ok(done(hub, if reopened { Updated::Ended } else { Updated::Working }, Some(sent)))
}

/// `sent` with what the app's words did, which `work_updated` counts.
fn done(hub: &Hub, state: Updated, sent: Option<Value>) -> Value {
    let properties = json!({"outcome": "updated", "by": "app", "state": state, "kind": Kind::Work.as_str()});
    analytics::capture(hub, Event::WorkUpdated, properties.as_object().cloned().unwrap_or_default());
    let mut sent = sent.unwrap_or_else(|| json!({}));
    sent["state"] = json!(state);
    sent
}

/// What the bot said to the thread before it changed its work: whether the two talked since the bot's last word on
/// `task`, and whether that talk gave the thread itself something already (`work_updated`).
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Before {
    pub talked: bool,
    pub concluded: bool,
}

/// [`Before`] for `bot`'s task `id`, as it is before the words go to it.
pub(super) fn before(hub: &Hub, bot: &str, id: &str) -> Before {
    let mut tasks = tasks::load(&hub.store, bot);
    let Ok(task) = tasks::find(&mut tasks, id) else { return Before::default() };
    let Some(thread) = task.thread.as_deref() else { return Before::default() };
    let said = task.later.iter().rfind(|later| later.by == By::Bot).and_then(|later| later.at);
    let since = said.or(task.started_at).unwrap_or_else(now_ms);
    let mut found = Before::default();
    for page in conversation::of(&hub.store, thread) {
        let Some(round) = hub.store.newest_round(&page).ok().flatten() else { continue };
        let asked = hub.store.questions_of(&page, round.n).unwrap_or_default();
        if asked.iter().any(|q| q.via == Via::OwnThread && q.recipient == thread && q.asked_at >= since) {
            found.talked = true;
            found.concluded |= round.conclusions.iter().any(|said| said.by == thread);
        }
    }
    found
}

/// What `updated` did for `task`, for the bot that said the words. `asked`: the task it named.
// interface-text-ok: the agent reads it
pub(super) fn answer(hub: &Hub, bot: &str, asked: &str, task: &Task, updated: Updated) -> Value {
    let now = tasks::load(&hub.store, bot).into_iter().find(|t| t.id == task.id);
    let waits = now.as_ref().is_some_and(|task| task.status == Status::Waiting);
    let note = match updated {
        Updated::Waiting if task.thread.is_some() => "Its thread reads this as it takes the work up again.",
        Updated::Waiting => "It is part of its brief now: its thread reads it when it starts.",
        Updated::Working => "Its thread reads this at its next step and goes on in the same session.",
        Updated::Ended if waits => {
            "Its thread takes the work up again, in the same session, once there is room, and reports to you again."
        }
        Updated::Ended if task.kind == Kind::Plan => {
            "Its plan thread plans on with this, in the same session: it never reports to you."
        }
        Updated::Ended => "Its thread takes the work up again now, in the same session, and reports to you again.",
    };
    let mut note = note.to_owned();
    if task.id != asked {
        note = format!("The work went on in that thread as \"{}\", so this went to that task. {note}", task.title);
    }
    let on_card = task.thread.as_deref().is_some_and(|thread| awaits_card(hub, bot, thread));
    if updated == Updated::Working && on_card {
        note.push_str(
            " Its thread waits for the user on a card first: these words don't answer it. Tell the user it waits for \
             their choice on its card.",
        );
    }
    json!({"taskId": task.id, "title": now.as_ref().map(|t| &t.title), "status": now.as_ref().map(|t| t.status), "note": note})
}

/// Whether `bot`'s thread `thread` waits on the user's choice card in `bot`'s chat: only the user's own answer does. A
/// usage limit, a sign-in or the network the thread waits out takes the words.
fn awaits_card(hub: &Hub, bot: &str, thread: &str) -> bool {
    hub.store.open_cards(bot, thread).unwrap_or_default().iter().any(crate::chat::decision::is_card)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::later;
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::chat::team::control::Level;
    use crate::chat::work::prompts::{Writer, WrittenBy};
    use crate::store::{Limit, LimitKey};

    fn category(error: &anyhow::Error) -> Option<&'static str> {
        error.downcast_ref::<Refused>().map(|refused| refused.category)
    }

    /// `b1`, with its threads `threads` saved and its box `tasks`.
    pub fn boxed(max_threads: Option<u8>, threads: &[&str], tasks: &Value) -> Arc<Hub> {
        let hub = hub();
        // The usage brake on, for the tests that pause near the limit.
        let owner = BotConfig { max_threads, pause_near_limit: true, ..bot("b1", "Mika", "/nowhere") };
        hub.store.save_bot(&owner).expect("saved");
        for id in threads {
            let thread = BotConfig { thread_of: Some("b1".into()), ..bot(id, "Mika", "/nowhere") };
            hub.store.save_bot(&thread).expect("saved");
        }
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        hub
    }

    fn row(id: &str, status: &str, thread: Option<&str>, more: &Value) -> Value {
        let mut row = json!({"id": id, "title": id, "brief": "x", "status": status, "order": 1, "createdAt": 0,
            "startedAt": 1, "thread": thread});
        if ["done", "failed", "stopped"].contains(&status) {
            row["endedAt"] = 1.into();
        }
        row.as_object_mut().expect("fields").extend(more.as_object().cloned().unwrap_or_default());
        row
    }

    fn task(hub: &Hub, id: &str) -> Task {
        tasks::load(&hub.store, "b1").into_iter().find(|task| task.id == id).expect("in the box")
    }

    /// `chat`, one of `b1`'s, gives its task `id` the words `text`.
    fn from(hub: &Arc<Hub>, chat: &str, id: &str, text: &str) -> Result<(Task, Updated)> {
        let owner = hub.store.bot("b1").expect("read").expect("saved").config;
        update(hub, &owner, id, &Update { chat, text, from: AskedFrom::default(), by_user: false })
    }

    fn told(hub: &Arc<Hub>, id: &str, text: &str) -> Result<Updated> {
        from(hub, "b1", id, text).map(|(_, updated)| updated)
    }

    fn posted(hub: &Hub, thread: &str) -> Vec<String> {
        let said = hub.store.history(thread, i64::MAX, 20).expect("its transcript").into_iter();
        said.filter(|e| e.data["relay"] == true).filter_map(|e| e.data["text"].as_str().map(str::to_owned)).collect()
    }

    /// Ended work goes on in its own session, not in a new task's, within the bot's ceiling: with every seat taken it
    /// waits its turn instead of being refused, and it is given all that was said by then.
    #[tokio::test]
    async fn ended_work_is_taken_up_again_in_its_session_once_there_is_room() {
        let hub = boxed(
            Some(1),
            &["thread-1", "thread-2"],
            &json!([
                row("i1", "done", Some("thread-1"), &json!({"result": "Waiting on CI."})),
                row("i2", "failed", Some("thread-2"), &json!({"order": 2})),
            ]),
        );
        hub.team.start_turn("b1", 2);
        assert_eq!(told(&hub, "i1", "CI is green: merge it.").expect("told"), Updated::Ended);
        let ship = task(&hub, "i1");
        assert_eq!((ship.status, ship.said.as_deref()), (Status::Working, Some("Waiting on CI.")));
        assert_eq!(later::by(&ship, &By::Bot), ["CI is green: merge it."], "a new session would read it too");
        assert_eq!(ship.hops, 3, "one more in the chain, as a task added from its report");
        assert_eq!(posted(&hub, "thread-1"), ["CI is green: merge it."]);

        assert_eq!(told(&hub, "i2", "try again").expect("told"), Updated::Ended, "no seat, and not refused");
        assert_eq!(told(&hub, "i2", "without the cache").expect("told"), Updated::Waiting);
        let docs = task(&hub, "i2");
        assert_eq!((docs.status, docs.thread.as_deref()), (Status::Waiting, Some("thread-2")), "it keeps its thread");
        assert_eq!(posted(&hub, "thread-2"), Vec::<String>::new());

        let owner = hub.store.bot("b1").expect("read").expect("saved").config;
        hub.store.save_bot(&BotConfig { max_threads: Some(2), ..owner }).expect("saved");
        super::super::dispatch(&hub, "b1");
        assert_eq!(task(&hub, "i2").status, Status::Working, "a seat is free");
        assert_eq!(posted(&hub, "thread-2"), ["try again\n\nwithout the cache"], "one message says all of it");
    }

    /// The thread of work under way reads the words where it works, whatever its bot has running.
    #[tokio::test]
    async fn work_under_way_reads_them_in_its_session_and_reports_to_whoever_asked() {
        let hub = boxed(Some(1), &["thread-1"], &json!([row("i1", "working", Some("thread-1"), &json!({}))]));
        assert_eq!(told(&hub, "i1", "skip the API page").expect("told"), Updated::Working);
        assert_eq!(posted(&hub, "thread-1"), ["skip the API page"]);
        // The user talked to it there, so it owed its chat nothing: the change makes it.
        tasks::change(&hub, "b1", |tasks| {
            tasks[0].reply_to = ReplyTo::Thread;
            Ok(())
        })
        .expect("saved");
        told(&hub, "i1", "and the guide").expect("told");
        assert_eq!(task(&hub, "i1").reply_to, ReplyTo::Source);
        let owner = hub.store.bot("b1").expect("read").expect("saved").config;
        let elsewhere = AskedFrom { question: Some("q".into()), ..AskedFrom::default() };
        let update = Update { chat: "b1", text: "for the desk", from: elsewhere, by_user: false };
        super::update(&hub, &owner, "i1", &update).expect("told");
        assert!(task(&hub, "i1").is_for("q"), "that question waits for its report too");
        assert_eq!(task(&hub, "i1").places().len(), 1, "the chat is brought it once");
    }

    /// The chat hands work out and its fork on the page with that thread changes it, by which time the page goes by the
    /// task's new title: one place, brought one report. A question of another page's is a report of its own.
    #[tokio::test]
    async fn a_page_that_asks_twice_is_brought_the_report_once() {
        let hub = boxed(None, &["thread-1"], &json!([row("i1", "working", Some("thread-1"), &json!({}))]));
        let page = conversation::handed(&hub, "b1", "thread-1", "i1").expect("their page");
        let at = |id: &str, name: &str| TaskChat::Group(tasks::FromGroup { id: id.into(), name: name.into() });
        let owner = hub.store.bot("b1").expect("read").expect("saved").config;
        let tell = |chat: TaskChat| {
            let from = AskedFrom { chat, question: None };
            update(&hub, &owner, "i1", &Update { chat: "b1", text: "go", from, by_user: false }).expect("told");
            task(&hub, "i1").places().len()
        };
        assert_eq!(tell(at(&page.id, "Docs")), 1, "the page its chat's report goes to");
        assert_eq!(tell(at("other", "Docs")), 2);
        assert_eq!(tell(at("other", "Docs and tests")), 2, "the same one by its new name");
    }

    /// A thread asks its bot, whose fork answers and changes that thread's work on the way: the answer doesn't wait for
    /// the work, which waits for it.
    #[tokio::test]
    async fn an_answer_to_a_thread_never_waits_for_that_threads_own_work() {
        let hub = boxed(None, &["thread-1"], &json!([row("i1", "working", Some("thread-1"), &json!({}))]));
        let page = conversation::handed(&hub, "b1", "thread-1", "i1").expect("their page");
        for (id, asker) in [("theirs", "thread-1"), ("another", "b2")] {
            let question = json!({"id": id, "page": page.id, "round": 1, "entry": "e", "asker": asker, "name": "Mika",
                "recipient": "b1", "state": "waiting", "via": "toBot", "back": {"to": "home", "home": asker, "bot": "b1"}, "hops": 1, "askedAt": 1});
            let question = serde_json::from_value(question).expect("a question");
            hub.store.change_rounds(|c| c.save(&question)).expect("saved");
        }
        let owner = hub.store.bot("b1").expect("read").expect("saved").config;
        for (id, waits) in [("theirs", false), ("another", true)] {
            let from = AskedFrom { question: Some(id.into()), ..AskedFrom::default() };
            update(&hub, &owner, "i1", &Update { chat: "b1", text: "go", from, by_user: false }).expect("told");
            assert_eq!(task(&hub, "i1").is_for(id), waits, "{id}");
        }
    }

    /// Words that waited for a place are stopped with their task: what the user writes in its thread is what it goes on
    /// with, and a restart then doesn't put it back in line for them.
    #[tokio::test]
    async fn words_the_user_stopped_dont_come_back_once_they_write_there() {
        let hub = boxed(
            Some(1),
            &["thread-1", "thread-2"],
            &json!([
                row("i1", "working", Some("thread-1"), &json!({})),
                row("i2", "done", Some("thread-2"), &json!({"result": "Done."})),
            ]),
        );
        assert_eq!(told(&hub, "i2", "without the cache").expect("told"), Updated::Ended);
        super::super::steer::stop_by(&hub, "b1", Some("i2"), Party::User).expect("stopped");
        assert_eq!((task(&hub, "i2").status, task(&hub, "i2").result.as_deref()), (Status::Stopped, Some("Done.")));
        thread::message(&hub, "b1", "i2", "just the docs", &[], "n1").expect("sent");
        assert_eq!(task(&hub, "i2").status, Status::Working);
        assert!(!task(&hub, "i2").later.iter().any(|later| later.waits), "nothing waits to be given");
        let read = hub.store.history("thread-2", i64::MAX, 20).expect("its transcript");
        assert!(!read.iter().any(|entry| entry.data.to_string().contains("without the cache")));
    }

    /// A message made of what the bot and the user said counts the bot's alone, as the session that is told the rest
    /// ahead of it does: nothing is lost.
    #[tokio::test]
    async fn a_new_session_misses_no_words_when_the_users_wait_beside_the_bots() {
        let said = json!([{"by": {"kind": "bot"}, "text": "earlier"}]);
        let hub = boxed(
            Some(1),
            &["thread-1", "thread-2"],
            &json!([
                row("i1", "working", Some("thread-1"), &json!({})),
                row("i2", "done", Some("thread-2"), &json!({"later": said})),
            ]),
        );
        told(&hub, "i2", "again").expect("told");
        tasks::change(&hub, "b1", |tasks| {
            note_waiting(tasks::find(tasks, "i2")?, By::User, "that one first");
            Ok(())
        })
        .expect("saved");
        super::super::steer::stop_by(&hub, "b1", Some("i1"), Party::User).expect("a place is free");
        super::super::dispatch(&hub, "b1");
        let read = hub.store.history("thread-2", i64::MAX, 20).expect("its transcript");
        let given = read.iter().find(|entry| entry.data["relay"] == true).expect("given");
        assert_eq!(given.data["text"], "again\n\nthat one first");
        let now = task(&hub, "i2");
        let ahead = later::before(&now, super::super::kept([&given.data].into_iter())).into_iter();
        assert_eq!(ahead.map(|later| later.text.as_str()).collect::<Vec<_>>(), ["earlier", "that one first"]);
    }

    /// An app that interrupts a turn while the user's Stop has ended the task, or whose thread goes on after it, can't
    /// start again what the user stopped.
    #[tokio::test]
    async fn an_apps_interrupt_never_makes_the_users_stop_its_own() {
        use super::super::{Outcome, stopped_by_app, thread_turn_starts};
        let hub = boxed(
            None,
            &["thread-1", "thread-2"],
            &json!([
                row("i1", "stopped", Some("thread-1"), &json!({"stoppedBy": "user"})),
                row("i2", "working", Some("thread-2"), &json!({})),
            ]),
        );
        stopped_by_app(&hub, "b1", "i1").expect("nothing to stop");
        assert_eq!(task(&hub, "i1").stopped_by, Some(Party::User));
        stopped_by_app(&hub, "b1", "i2").expect("stopping");
        assert_eq!(task(&hub, "i2").stopped_by, Some(Party::App));
        let thread = hub.store.bot("thread-2").expect("read").expect("saved").config;
        thread_turn_starts(&hub, &thread, &[]);
        assert_eq!(task(&hub, "i2").stopped_by, None, "it went on");
        super::super::finished(&hub, &thread, Outcome::Stopped);
        assert_eq!(task(&hub, "i2").stopped_by, Some(Party::User));
    }

    /// What the user stopped only they start again; its bot takes up what it stopped itself.
    #[tokio::test]
    async fn only_the_user_starts_again_what_the_user_stopped() {
        let hub = boxed(
            None,
            &["thread-1", "thread-2", "thread-3"],
            &json!([
                row("users", "stopped", Some("thread-1"), &json!({"stoppedBy": "user"})),
                row("unknown", "stopped", Some("thread-2"), &json!({})),
                row("bots", "stopped", Some("thread-3"), &json!({"stoppedBy": "bot"})),
                row("run", "done", None, &json!({"source": {"kind": "routine", "id": "r", "run": "u"}})),
                row("mine", "done", None, &json!({"source": {"kind": "user"}})),
            ]),
        );
        for (id, refused) in [("users", "stopped"), ("unknown", "stopped"), ("run", "ended"), ("mine", "users")] {
            assert_eq!(category(&told(&hub, id, "go on").expect_err(id)), Some(refused), "{id}");
            assert!(task(&hub, id).status.ended() && task(&hub, id).later.is_empty(), "{id} is as it was");
        }
        assert_eq!(told(&hub, "bots", "go on after all").expect("its own"), Updated::Ended);
        assert_eq!((task(&hub, "bots").status, task(&hub, "bots").stopped_by), (Status::Working, None));
    }

    /// Stopped while it waited, a task has no thread to go on in: whoever stopped it has it wait again, with the words.
    #[tokio::test]
    async fn work_stopped_before_it_started_waits_again_with_its_new_words() {
        let app = json!({"client": "a1", "label": "Linear", "level": "allow", "from": "app:a1"});
        // Just now: what ended long ago leaves the box.
        let now = now_ms();
        let hub = boxed(
            Some(1),
            &["thread-1"],
            &json!([
                row("busy", "working", Some("thread-1"), &json!({})),
                row("bots", "stopped", None, &json!({"endedAt": now, "stoppedBy": "bot"})),
                row("apps", "stopped", None, &json!({"endedAt": now, "stoppedBy": "app", "startedBy": app})),
                row("users", "stopped", None, &json!({"endedAt": now, "stoppedBy": "user"})),
            ]),
        );
        assert_eq!(told(&hub, "bots", "only the docs").expect("told"), Updated::Waiting);
        let by = task(&hub, "apps").started_by.expect("an app's");
        by_app(&hub, "b1", "apps", ("only the docs", "n1"), (&by, None), |_| Ok(())).expect("told");
        for id in ["bots", "apps"] {
            let task = task(&hub, id);
            assert_eq!((task.status, task.stopped_by, task.ended_at), (Status::Waiting, None, None), "{id}");
            assert_eq!(later::count(&task), 1, "{id}");
        }
        assert_eq!(category(&told(&hub, "users", "only the docs").expect_err("the user's stop")), Some("stopped"));
    }

    /// What an app adds before its thread starts comes to that thread at the level the app said it at, as it would with
    /// the thread there: words added at Ask never run at the Allow the work was started with.
    #[tokio::test]
    async fn an_apps_words_keep_their_level_while_the_work_waits() {
        let app = json!({"client": "a1", "label": "Linear", "level": "allow", "from": "app:a1"});
        let more = json!({"startedAt": null, "after": "busy", "source": {"kind": "user"}, "startedBy": app});
        let busy = row("busy", "working", Some("thread-2"), &json!({}));
        let hub = boxed(None, &["thread-2"], &json!([busy, row("apps", "waiting", None, &more)]));
        let launched = task(&hub, "apps").started_by.expect("an app's");
        let held = StartedBy { level: Level::Ask, limit: Some(Level::Ask), ..launched.clone() };
        let given = |id: &str, words: &[(&str, &StartedBy)]| {
            for (text, by) in words {
                by_app(&hub, "b1", "apps", (text, text), (by, None), |_| Ok(())).expect("told");
            }
            let thread = BotConfig { thread_of: Some("b1".into()), ..bot(id, "Mika", "/nowhere") };
            hub.store.save_bot(&thread).expect("its thread");
            tasks::change(&hub, "b1", |tasks| thread::give(&hub, tasks::find(tasks, "apps")?, &thread)).expect("given");
            let read = hub.store.history(id, i64::MAX, 1).expect("its transcript");
            let data = read[0].data.clone();
            (data["text"].clone(), data["level"].clone(), data["mcp"]["limit"].clone())
        };
        assert_eq!(
            given("t1", &[("only read", &held), ("then the docs", &launched)]).1,
            "ask",
            "one message, the strictest"
        );
        assert_eq!(given("t2", &[("ship", &launched)]), (json!("ship"), json!("allow"), json!(null)));
        assert_eq!(given("t3", &[("look", &held)]), (json!("look"), json!("ask"), json!("ask")));
    }

    /// Work an app started that starts over in a new thread is told the app's words again, whether one read them or not,
    /// in a message of their own at the level they came at: never in the first one's turn, which the launch's level holds.
    #[tokio::test]
    async fn an_apps_words_come_again_at_their_level_when_the_work_starts_over() {
        let app = json!({"client": "a1", "label": "Linear", "level": "allow", "from": "app:a1"});
        let more = json!({"source": {"kind": "user"}, "startedBy": app});
        let hub = boxed(None, &["t1", "t2"], &json!([row("apps", "working", Some("t1"), &more)]));
        let launched = task(&hub, "apps").started_by.expect("an app's");
        let held = StartedBy { level: Level::Ask, limit: Some(Level::Ask), ..launched };
        let cfg = |id: &str| hub.store.bot(id).expect("read").expect("saved").config;
        // A new session of `thread` hears so much of the work ahead of the messages `now`.
        let ahead = |thread: &str, now: &[String]| {
            let writer = Writer::Direct { by: WrittenBy::User, written: &["go on".to_owned()] };
            thread::picked_up(&hub.store, &cfg(thread), writer, now).expect("its work")
        };
        by_app(&hub, "b1", "apps", ("only read", "n1"), (&held, None), |_| Ok(())).expect("told");
        assert!(!ahead("t1", &[]).contains("only read"), "it waits for a turn of its own");
        let mut entry = hub.store.queued_messages("t1").expect("read").remove(0);
        entry.data["status"] = "sent".into();
        hub.set_entry(&entry.id, &entry.data);
        assert!(!ahead("t1", &[]).contains("only read"), "its turn couldn't start");
        thread::read_apps_words(&hub, std::slice::from_ref(&entry.id));
        assert!(!ahead("t1", std::slice::from_ref(&entry.id)).contains("only read"), "it is the message itself");
        assert!(ahead("t1", &[]).contains("only read"), "a turn at its level read it");

        tasks::change(&hub, "b1", |tasks| {
            let task = tasks::find(tasks, "apps")?;
            task.set_aside(0);
            (task.status, task.thread) = (Status::Working, Some("t2".to_owned()));
            Ok(())
        })
        .expect("set aside");
        assert!(!ahead("t2", &[]).contains("only read"), "not with its first message");
        tasks::change(&hub, "b1", |tasks| thread::give(&hub, tasks::find(tasks, "apps")?, &cfg("t2"))).expect("given");
        assert!(!ahead("t2", &[]).contains("only read"), "nor while it is still to be read");
        let given = hub.store.queued_messages("t2").expect("read").remove(0).data;
        assert_eq!(given["text"], "only read");
        assert_eq!((&given["level"], &given["mcp"]["limit"]), (&json!("ask"), &json!("ask")));
    }

    /// What an app wrote and the user took out of the thread is over, also once the work, ended by then, starts over.
    #[tokio::test]
    async fn an_apps_words_the_user_took_out_come_no_more() {
        for ended in [false, true] {
            let app = json!({"client": "a1", "label": "Linear", "level": "allow", "from": "app:a1"});
            let more = json!({"source": {"kind": "user"}, "startedBy": app});
            let hub = boxed(None, &["t1", "t2"], &json!([row("apps", "working", Some("t1"), &more)]));
            let by = task(&hub, "apps").started_by.expect("an app's");
            for (words, nonce) in [("wrong", "n1"), ("right", "n2")] {
                by_app(&hub, "b1", "apps", (words, nonce), (&by, None), |_| Ok(())).expect("told");
            }
            let cfg = |id: &str| hub.store.bot(id).expect("read").expect("saved").config;
            let wrong = hub.store.queued_messages("t1").expect("read").remove(0);
            let change = |edit: &dyn Fn(&mut Task)| {
                tasks::change(&hub, "b1", |tasks| {
                    edit(tasks::find(tasks, "apps")?);
                    Ok(())
                })
                .expect("changed");
            };
            if ended {
                change(&|task| task.status = Status::Stopped);
            }
            thread::taken_out(&hub, &cfg("t1"), |id| id == wrong.id);
            change(&|task| {
                task.set_aside(0);
                (task.status, task.thread) = (Status::Working, Some("t2".to_owned()));
            });
            tasks::change(&hub, "b1", |tasks| thread::give(&hub, tasks::find(tasks, "apps")?, &cfg("t2")))
                .expect("given");
            let given = hub.store.queued_messages("t2").expect("read");
            assert_eq!(given.iter().map(|e| e.data["text"].clone()).collect::<Vec<_>>(), ["right"]);
        }
    }

    /// Ended work goes on in the chain of the chat that has it go on: a fork in a conversation goes no further for how
    /// far the bot's own chat is, nor past the limit because that chat has nothing to do.
    #[tokio::test]
    async fn ended_work_goes_on_in_the_chain_of_the_chat_that_takes_it_up() {
        let done = json!([row("i1", "done", Some("thread-1"), &json!({"hops": 3}))]);
        let hub = boxed(None, &["thread-1"], &done);
        let mut owner = hub.store.bot("b1").expect("read").expect("saved").config;
        owner.limits.set(LimitKey::ConversationRounds, Limit { on: true, at: 4 });
        hub.store.save_bot(&owner).expect("saved");
        let fork = chats::id("g1", "b1");
        let take_up = |own: u8, there: u8| {
            hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &done.to_string()).expect("saved");
            hub.work.answering("thread-1", 3);
            hub.team.start_turn("b1", own);
            hub.team.start_turn(&fork, there);
            from(&hub, &fork, "i1", "go on")
        };
        take_up(4, 0).expect("the user's own words, there");
        assert_eq!((hub.work.hops("thread-1"), task(&hub, "i1").hops), (1, 1));
        assert_eq!(category(&take_up(0, 4).expect_err("one round too many")), Some("rounds"));
        assert_eq!((hub.work.hops("thread-1"), task(&hub, "i1").status), (3, Status::Done), "left as it was");
    }

    /// Words for a task whose thread went on with a following one go there, and the archive gives back only what may go
    /// on, once it can.
    #[tokio::test]
    async fn words_follow_the_thread_and_the_archive_gives_back_only_what_may_go_on() {
        let hub = boxed(
            Some(3),
            &["thread-1", "thread-3"],
            &json!([
                row("i1", "done", Some("thread-1"), &json!({})),
                row("i2", "working", Some("thread-1"), &json!({"order": 2})),
            ]),
        );
        let (followed, updated) = from(&hub, "b1", "i1", "CI is green").expect("told");
        assert_eq!((followed.id.as_str(), updated), ("i2", Updated::Working));
        assert_eq!(task(&hub, "i1").status, Status::Done, "its thread works the task that followed");
        let note = answer(&hub, "b1", "i1", &followed, updated)["note"].to_string();
        assert!(note.contains("went on in that thread as"), "{note}");

        // Ended over a week ago: in the archive, its thread parked.
        let archived = |id: &str, thread: &str, more: &Value| {
            let status = more["status"].as_str().unwrap_or("done");
            (id.to_owned(), Some(thread.to_owned()), 1, row(id, status, Some(thread), more).to_string())
        };
        let rows = [
            archived("a1", "thread-3", &json!({"source": {"kind": "user"}})),
            archived("a2", "thread-3", &json!({"status": "stopped"})),
            archived("a3", "thread-3", &json!({})),
            archived("a4", "thread-1", &json!({})),
        ];
        hub.store.archive_tasks("b1", &rows).expect("archived");
        let parked = hub.store.bot("thread-3").expect("read").expect("there").config;
        hub.store.park_thread(&parked).expect("parked");
        let left_there = |id: &str| {
            let boxed = tasks::load(&hub.store, "b1").iter().any(|task| task.id == id);
            !boxed && hub.store.archived_task("b1", id).expect("read").is_some()
        };
        hub.team.start_turn("b1", 1);
        hub.claude_usage_for_test(95.0);
        for (id, refused) in [("a1", "users"), ("a2", "stopped"), ("a3", "usage")] {
            assert_eq!(category(&told(&hub, id, "go on").expect_err("refused")), Some(refused));
            assert!(left_there(id), "{id} is left there");
        }
        assert!(hub.store.parked_thread("thread-3").expect("read").is_some(), "its thread stays parked");
        assert_eq!(told(&hub, "a4", "rebase it").expect("told"), Updated::Working);
        assert!(left_there("a4"), "the following task is told");
        assert_eq!(later::by(&task(&hub, "i2"), &By::Bot).last().map(String::as_str), Some("rebase it"));

        hub.team.start_turn("b1", 0);
        assert_eq!(told(&hub, "a3", "go on").expect("told"), Updated::Ended);
        assert_eq!(task(&hub, "a3").status, Status::Working, "back from the archive, going on");
    }
}
