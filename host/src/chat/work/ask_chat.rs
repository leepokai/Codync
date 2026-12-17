//! A thread asks its bot's chat a question (`ask_chat`), `tell_thread`'s `reply` the other way round.
//! Asynchronous, as all talk between agents is (docs/architecture/conversation-runtime.md): the call hands the question
//! over and returns at once. The question is a turn of its own in the bot's chat (`Cmd::TaskAnswer`, as a thread's
//! answer is), which answers it with `answer_thread` from what it knows; the answer reaches the thread as a message
//! (`tell_thread`'s `now`), at its next step or as a turn of its own. A thread whose turn ends while its question is
//! open waits for it: its task isn't over (`agent::bot` holds it, `Held::Question`). What only the user can decide, the
//! chat says so and the thread asks them itself (`request_decision`): a host-started turn can't put a card in front of
//! them. For the tasks the chat handed out and the threads the user or an outside app started ([`may_ask`]); one
//! question at a time a thread. An app's question carries the app's level, and the chat's turn is held to it
//! (docs/plans/trust-domains.md); the chat answers such a thread's open question and nothing else, and shows a row for
//! it ([`ROW`]). A thread's choice card waiting for the user, the
//! chat answers with `answer_thread`'s `forUser`, only on the user's word in their message this turn (`Cmd::AnswerForUser`).

use super::level as msg_level;
use super::tasks::{self, Kind, Task};
use super::tell::{self, Ended, Passed, Words};
use super::thread::Refused;
use super::{MAX_BRIEF, prompts};
use crate::LockExt;
use crate::access::{self, Level};
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::chat::team::Hold;
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane};
use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// The thread's tool.
pub const TOOL: &str = "ask_chat";
/// The bot's tool that answers it.
pub const ANSWER: &str = "answer_thread";

/// What a thread's task waits on between turns (`Work::questions`, by thread): the task it asked in, and who it
/// asked.
pub(super) struct Waiting {
    pub task: String,
    pub on: On,
}

/// Who a waiting thread asked.
pub(super) enum On {
    /// Its bot's chat (`ask_chat`).
    Chat(Question),
    /// Another thread (`tell_thread`'s `reply`, `super::peer`): that thread, its task and how the asker is told of it
    /// (`peer::FROM`).
    Thread { thread: String, task: String, from: Value },
}

/// A question a thread put to its bot's chat, which the chat's turn on it follows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    thread: String,
    /// Tells it from the thread's next one.
    id: String,
    /// Its row in the chat ([`Shown`]), when it has one.
    row: Option<String>,
}

impl Question {
    fn new(thread: &str) -> Self {
        Self { thread: thread.to_owned(), id: uuid::Uuid::new_v4().to_string(), row: None }
    }
}

/// The field of a question's row in the bot's chat: `{taskId, title, app?, status, held?}`. Only for a thread the user or
/// an outside app started, which the chat's reader doesn't see otherwise.
const ROW: &str = "threadAsk";

/// Where a question stands, on its row ([`ROW`]'s `status`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Shown {
    /// Its turn hasn't started.
    Queued,
    Working,
    Done,
    /// It closed without an answer.
    Failed,
}

/// Puts the row of `task`'s question in the chat of `bot`.
fn add_row(hub: &Hub, bot: &str, task: &Task) -> Option<String> {
    if !task.source.is_user() {
        return None;
    }
    let mut ask = json!({"taskId": task.id, "title": task.title, "status": Shown::Queued});
    if let Some(by) = &task.started_by {
        ask["app"] = json!({"label": by.label});
    }
    let data = json!({"text": format!("Message from {}", task.title), "style": "info", ROW: ask});
    hub.add_entry(&Lane::main(bot), EntryKind::Notice, hub.store.max_turn(bot) + 1, &data).map(|e| e.id)
}

/// Shows on `row` where its question stands; one that is over stays so.
fn show(hub: &Hub, row: &str, shown: Shown) {
    edit_row(hub, row, |ask| {
        let over = ask["status"] == json!(Shown::Done) || ask["status"] == json!(Shown::Failed);
        if !over {
            ask["status"] = json!(shown);
        }
        !over
    });
}

/// The chat's turn for `question` runs, lowered to `held` for it if it was. A quick answer may be in already.
pub fn taken(hub: &Hub, question: &Question, held: Option<Level>) {
    let Some(row) = question.row.as_deref() else { return };
    if let Some(held) = held {
        edit_row(hub, row, |ask| {
            ask["held"] = held.word().into();
            true
        });
    }
    show(hub, row, Shown::Working);
}

/// The chat's turn for `question` never started, failed or was stopped. Unless it answered first, its thread stops
/// waiting for an answer and hears why.
pub fn unheard(hub: &Arc<Hub>, question: &Question) {
    let thread = question.thread.as_str();
    let task = {
        let questions = hub.work.questions.locked();
        let open = questions.get(thread).filter(|w| matches!(&w.on, On::Chat(open) if open == question));
        let Some(wait) = open else { return };
        wait.task.clone()
    };
    let Some(bot) = hub.store.bot(thread).ok().flatten().map(|row| row.config.owner().to_owned()) else { return };
    if let Some(row) = &question.row {
        show(hub, row, Shown::Failed);
    }
    let close = || drop(hub.work.questions.locked().remove(thread));
    let text = "Your chat's turn on your question was stopped or failed before it answered, so no answer comes. Go on \
                without it.";
    let words = Words { text, now: true, passed: Passed::Told, ended: Ended::Refuse, hold: Hold::FREE };
    if let Err(error) = tell::tell_closing(hub, &bot, &task, &words, close) {
        tracing::warn!(task, error = format!("{error:#}"), "couldn't tell a thread its question wasn't heard");
        return;
    }
    counted(hub, Event::ChatAnswered, Closed::Unanswered);
}

fn edit_row(hub: &Hub, row: &str, change: impl FnOnce(&mut Value) -> bool) {
    let saved = hub.edit_entry(row, |e| Ok(e.data[ROW].is_object() && change(&mut e.data[ROW])));
    if let Err(error) = saved {
        tracing::warn!(row, error = format!("{error:#}"), "couldn't show where a thread's question stands");
    }
}

/// At host start: the questions the last process left open are gone with it, and their rows say so.
pub fn expire(hub: &Hub) {
    match hub.store.open_thread_asks() {
        Ok(rows) => rows.iter().for_each(|row| show(hub, &row.id, Shown::Failed)),
        Err(error) => {
            crate::analytics::errors::host_error!(
                hub,
                "couldn't read the threads' open questions",
                error = format!("{error:#}")
            );
        }
    }
}

/// How an `ask_chat` call came out: `chat_asked`'s `outcome`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Asked {
    /// Handed to the bot's chat.
    Asked,
    Refused,
}

/// How an open question closed: `chat_answered`'s `outcome`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Closed {
    /// The bot's `answer_thread` reached the thread.
    Answered,
    /// Its task ended or was set aside first.
    Unanswered,
}

pub(super) fn counted(hub: &Hub, event: Event, outcome: impl Serialize) {
    let properties = json!({"outcome": outcome});
    analytics::capture(hub, event, properties.as_object().cloned().unwrap_or_default());
}

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Ask your bot's chat (the one that gave you this task, or whose thread the user opened here) a question while you work: what it or the user meant, a choice within the task, a fact you can't find yourself. Use it instead of stopping or guessing on something that matters: your chat answers from what it knows, and when only the user can decide, it says so and you ask them with request_decision. The call hands the question over and returns at once; it never waits. The answer comes to you later as a message from your chat. Go on with what doesn't depend on it, or end your turn: your task waits for the answer and goes on with it.",
        "inputSchema": {"type": "object", "properties": {
            "question": {"type": "string", "description": "What to ask, standing alone: your chat sees only this and the task's title."},
        }, "required": ["question"]},
        "annotations": {"readOnlyHint": false, "idempotentHint": false},
    })
}

pub fn answer_tool() -> Value {
    json!({
        "name": ANSWER,
        "description": "Answer one of your working threads that waits for an answer. Its question to you (ask_chat): your answer goes to it as a message, and it goes on with it; answer from what you know (this chat, your memory, the files), and what only the user can decide (their own preference), say so in your answer, and the thread asks them on a card. Its choice card waiting for the user (work_status: awaiting user), with forUser: when the user's message you're answering gives their answer or tells you to answer it (\"pick the suggested one\", \"1 as suggested, 2 changed to ...\"), answer the card for them this way instead of stopping the task or adding a new one: the card is answered as their press would be, marked as answered by you on their word, and the thread goes on in its own session. Never answer a card for the user without their word in this turn, and never an approval or sign-in (only their press answers those). The call hands the answer over and returns at once.",
        "inputSchema": {"type": "object", "properties": {
            "thread": {"type": "string", "description": "The thread that waits: the taskId of the task it works on."},
            "answer": {"type": "string", "description": "Your answer, as the thread should read it. With forUser: the option as written on the card, its number, or the user's own words."},
            "forUser": {"type": "boolean", "description": "Answer the thread's choice card for the user, on their word in the message you're answering."},
        }, "required": ["thread", "answer"]},
        "annotations": {"readOnlyHint": false, "idempotentHint": false},
    })
}

/// What `ask_chat` returns: the question is with the chat.
const ASKED_NOTE: &str = "Your chat has your question. Its answer comes to you later as a message from your chat. \
    Go on with what doesn't depend on it, or end your turn: your task waits for the answer and goes on with it.";

/// `ask_chat {question}` from `thread`: hands it to the bot's chat and returns at once, `{asked: true, note}`.
pub async fn ask(hub: &Arc<Hub>, thread: &str, args: &Value) -> Result<Value> {
    let (h, t, a) = (hub.clone(), thread.to_owned(), args.clone());
    let (from, asked) = tokio::task::spawn_blocking(move || {
        let task = h.store.bot(&t).ok().flatten().and_then(|row| super::task_of(&h.store, &row.config));
        (task.as_ref().map(asker), put(&h, &t, &a))
    })
    .await?;
    let outcome = if asked.is_ok() { Asked::Asked } else { Asked::Refused };
    let properties = json!({"outcome": outcome, "from": from});
    analytics::capture(hub, Event::ChatAsked, properties.as_object().cloned().unwrap_or_default());
    asked?;
    Ok(json!({"asked": true, "note": ASKED_NOTE}))
}

/// Whose thread `task` is: `chat_asked`'s `from`.
pub(super) fn asker(task: &Task) -> &'static str {
    if task.started_by.is_some() { "app" } else { task.source.kind() }
}

/// Whether the thread of `task`, one of `owner`'s, may ask its chat: work the chat handed out, or a thread the user or
/// an outside app started. Not a routine's run, a plan thread, or a thread without a bot.
fn may_ask(owner: &BotConfig, task: &Task) -> bool {
    !owner.plain && task.kind == Kind::Work && task.source.own()
}

/// Puts `thread`'s question to its bot's chat, open until it is answered or its task ends.
fn put(hub: &Hub, thread: &str, args: &Value) -> Result<()> {
    let invalid = |why: &str| Refused::error("invalid", why.to_owned());
    let question = args["question"].as_str().map(str::trim).filter(|q| !q.is_empty());
    let question = question.ok_or_else(|| invalid("question is required"))?;
    if question.len() > MAX_BRIEF {
        return Err(invalid(&format!("question is at most {MAX_BRIEF} bytes")));
    }
    let cfg = hub.store.bot(thread)?.map(|row| row.config).filter(BotConfig::is_thread);
    let owner = cfg.as_ref().map(|cfg| hub.store.bot(cfg.owner())).transpose()?.flatten().map(|row| row.config);
    let task = cfg.as_ref().and_then(|cfg| super::task_of(&hub.store, cfg));
    let (Some(owner), Some(task)) = (owner, task) else { return Err(not_handed_out()) };
    if !may_ask(&owner, &task) {
        return Err(not_handed_out());
    }
    let hold = level(hub, thread, &owner, &task)?;
    let mut asked = Question::new(thread);
    {
        let mut questions = hub.work.questions.locked();
        if questions.contains_key(thread) {
            let why = "a question of yours waits for its answer already: it comes to you as a message";
            return Err(Refused::error("busy", why.to_owned()));
        }
        questions.insert(thread.to_owned(), Waiting { task: task.id.clone(), on: On::Chat(asked.clone()) });
    }
    asked.row = add_row(hub, &owner.id, &task);
    let open = hub.work.questions.locked().get_mut(thread).map(|wait| wait.on = On::Chat(asked.clone()));
    if open.is_none() {
        if let Some(row) = &asked.row {
            show(hub, row, Shown::Failed);
        }
        return Err(Refused::error("ended", "your task ended: nothing was asked".to_owned()));
    }
    let prompt = prompts::question(&task, question);
    // A task from a conversation asks there: that is where the bot knows what it was for.
    let conversation = task.chat.group().filter(|g| crate::chat::team::conversation::get(&hub.store, &g.id).is_some());
    if let Some(group) = conversation {
        crate::chat::group::speak::question(hub, &group.id, &owner.id, prompt, task.hops, hold, asked);
    } else {
        hub.send_cmd(&owner.id, Cmd::TaskAnswer { prompt, hops: task.hops, hold, question: Some(asked) })
            .inspect_err(|_| forget(hub, thread))?;
    }
    msg_level::record_cross_domain(hub, task.started_by.as_ref(), None, "ask_chat", Level::of(hold.carried), "sent");
    Ok(())
}

fn not_handed_out() -> anyhow::Error {
    let why = "ask_chat is for a thread working for its bot's chat, the user or an app: here, say what you need in \
               your message, or call request_decision when the user must choose";
    Refused::error("not_handed_out", why.to_owned())
}

/// What holds the chat's turn on the question of `thread`, on `task` of `owner`'s: the stricter of what its turn carries
/// and what the access rules let its app do with the bot now, or for this computer's own thread its row. Refused where they let it send nothing, or where the bot's
/// agent can't be held to it.
fn level(hub: &Hub, thread: &str, owner: &BotConfig, task: &Task) -> Result<Hold> {
    let by = task.started_by.as_ref();
    let domain = msg_level::domain_on_owner(hub, owner, by);
    let row = if by.is_none() { access::local_level(&hub.store) } else { Level::Allow };
    let access = access::stricter(domain.ceiling(), hub.ceilings.passes_on(thread));
    let hold = Hold::message(access).with_row(row.ceiling());
    let refuse = |category, outcome, why: &str| {
        msg_level::record_cross_domain(hub, by, None, "ask_chat", domain, outcome);
        Err(Refused::error(category, why.to_owned()))
    };
    if !row.sends() {
        return refuse(
            "local_rule",
            "refused",
            "the user closed messages between this computer's bots and threads: nothing was asked",
        );
    }
    if !domain.sends() {
        return refuse("denied", "refused", "this computer's access rules don't let this thread message its bot");
    }
    if !hub.ceilings.can_hold(&hub.store, owner, hold.access()) {
        let why = "your bot's agent has no mode careful enough to handle your question: nothing was asked";
        return refuse("cant_hold", "cant_hold", why);
    }
    Ok(hold)
}

/// Whether `thread` has a question no one answered yet, to its chat, another thread or, from a routine's run, another
/// bot (`thread_reply`): its task waits for the answer.
pub fn waits(hub: &Hub, thread: &str) -> bool {
    hub.work.questions.locked().contains_key(thread) || super::thread_reply::waits(hub, thread)
}

/// Where `answer_thread` went: `thread_answered`'s `outcome`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Went {
    /// To the thread's open `ask_chat` question.
    Question,
    /// To the thread's choice card, for the user on their word (`forUser`).
    Card,
    /// To the thread as words passed on: it had no question open.
    Told,
    Failed,
}

/// What `answer_thread` does once it has looked: done already, or the thread's card to answer for the user.
enum Route {
    Done(Value, Went),
    Card { task: String, thread: String, answer: String, message: String },
}

/// How long `answer_thread`'s `forUser` waits for the thread's actor to take the answer: only its queue.
const TAKEN: std::time::Duration = std::time::Duration::from_secs(10);

/// What `forUser` returns once the card is answered.
const CARD_NOTE: &str = "Answered on its card for the user, as their press would: the card shows it was you, on \
    their word. The thread goes on with it as their choice.";

/// `answer_thread {thread, answer, forUser?}` from `chat` (a bot's chat): the answer to the thread's `ask_chat`
/// question, or with `forUser`, the user's answer on the thread's choice card (`request_decision`), given in the user's
/// own message this turn answers. A thread that waits on the user refuses a plain answer: it wouldn't reach the card
/// (the old silent no-op: the words were passed on and the card kept waiting). Asynchronous: the thread goes on with
/// it later.
pub async fn answer(hub: &Arc<Hub>, chat: &str, args: &Value) -> Result<Value> {
    let (h, c, a) = (hub.clone(), chat.to_owned(), args.clone());
    let routed = tokio::task::spawn_blocking(move || route(&h, &c, &a)).await?;
    let result = match routed {
        Ok(Route::Done(value, went)) => Ok((value, went)),
        Ok(Route::Card { task, thread, answer, message }) => {
            for_user(hub, &thread, answer, message).await.map(|choice| {
                (json!({"taskId": task, "answered": "card", "choice": choice, "note": CARD_NOTE}), Went::Card)
            })
        }
        Err(error) => Err(error),
    };
    let mut properties = json!({"outcome": result.as_ref().map_or(Went::Failed, |(_, went)| *went)});
    if let Err(error) = &result {
        properties["error"] = error.downcast_ref::<Refused>().map_or("other", |refused| refused.category).into();
    }
    analytics::capture(hub, Event::ThreadAnswered, properties.as_object().cloned().unwrap_or_default());
    result.map(|(value, _)| value)
}

/// `answer_thread`'s checks, and the answer to an `ask_chat` question (or words passed on), which need no actor.
fn route(hub: &Arc<Hub>, chat: &str, args: &Value) -> Result<Route> {
    let bot = &super::tools::chat_owner(hub, chat);
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let invalid = |why: String| Refused::error("invalid", why);
    let id = tell::named(args)?;
    let answer = text("answer").ok_or_else(|| invalid("answer is required".into()))?;
    if answer.len() > MAX_BRIEF {
        return Err(invalid(format!("answer is at most {MAX_BRIEF} bytes")));
    }
    let thread = tasks::thread_of_task(&hub.store, bot, id);
    let is_open = |w: &Waiting| w.task == id && matches!(w.on, On::Chat(_));
    let asked = thread.as_ref().is_some_and(|thread| hub.work.questions.locked().get(thread).is_some_and(is_open));
    // A thread the user or an app started is theirs: the chat answers what it asked, and nothing more.
    if !asked || args["forUser"] == true {
        super::tools::the_bots(hub, bot, id)?;
    }
    let level = hub.ceilings.access(chat);
    if args["forUser"] == true {
        if level.is_ceiling() {
            let why = "forUser isn't available in a held turn: only the user's own message answers their card";
            return Err(Refused::error("held", why));
        }
        // Only the user's own message, in their chat with the bot, answers for them: a turn the host started (a
        // report, a thread's question, the watchdog) has none.
        let message = Some(chat).filter(|chat| chat == bot).and_then(|chat| hub.runtime(chat).message);
        let Some(message) = message else {
            let why = "forUser is only for the user's answer in their own message, in a turn that answers it: \
                       without their word, tell them the thread waits for their choice on its card";
            return Err(Refused::error("no_users_word", why));
        };
        let thread = thread.ok_or_else(|| Refused::error("no_card", "that task has no thread working on it"))?;
        return Ok(Route::Card { task: id.to_owned(), thread, answer: answer.to_owned(), message });
    }
    if level.is_ceiling() && !asked {
        let why = "in a held turn, answer_thread may only answer a thread's open question";
        return Err(Refused::error("held", why));
    }
    if !asked && thread.as_ref().is_some_and(|thread| super::tools::awaits_card(hub, bot, thread)) {
        let why = "that thread waits on the user (its card in your chat), not on you: words passed on don't answer \
                   it. If the user gave you their answer in the message you're answering, call again with forUser: \
                   true; else tell them it waits for their choice";
        return Err(Refused::error("awaits_user", why));
    }
    let mut closed = None;
    let close = || {
        let mut questions = hub.work.questions.locked();
        closed = thread
            .as_ref()
            .filter(|thread| questions.get(*thread).is_some_and(is_open))
            .and_then(|thread| questions.remove(thread));
    };
    let words = Words {
        text: answer,
        now: true,
        passed: Passed::Told,
        ended: Ended::Refuse,
        hold: Hold::message(hub.ceilings.answers_at(chat)),
    };
    let status = tell::tell_closing(hub, bot, id, &words, close)?.status();
    let open = closed.is_some();
    if let Some(Waiting { on: On::Chat(Question { row: Some(row), .. }), .. }) = &closed {
        show(hub, row, Shown::Done);
    }
    if open {
        counted(hub, Event::ChatAnswered, Closed::Answered);
        let by = tasks::load(&hub.store, bot).into_iter().find(|task| task.id == id).and_then(|task| task.started_by);
        msg_level::record_cross_domain(hub, None, by.as_ref(), "answer", Level::of(level), "sent");
    }
    let went = if open { Went::Question } else { Went::Told };
    Ok(Route::Done(json!({"taskId": id, "status": status}), went))
}

/// Hands `answer` to `thread`'s actor for its open choice card, on the user's word in `message`; the option it chose
/// (or the user's own words).
async fn for_user(hub: &Arc<Hub>, thread: &str, answer: String, message: String) -> Result<Value> {
    if !hub.has_actor(thread) {
        return Err(Refused::error("no_card", crate::chat::decision::NO_CARD));
    }
    let (reply, taken) = tokio::sync::oneshot::channel();
    hub.send_cmd(thread, Cmd::AnswerForUser { answer, message, reply })?;
    let answered = tokio::time::timeout(TAKEN, taken)
        .await
        .map_err(|_| anyhow::anyhow!("the thread did not take the answer"))?
        .map_err(|_| anyhow::anyhow!("the thread stopped before taking the answer"))??;
    Ok(answered["choice"].clone())
}

/// `thread`'s task ended or was set aside: its open question goes unanswered.
pub(super) fn forget(hub: &Hub, thread: &str) {
    let open = hub.work.questions.locked().remove(thread);
    match open.map(|w| w.on) {
        Some(On::Chat(question)) => {
            if let Some(row) = question.row {
                show(hub, &row, Shown::Failed);
            }
            counted(hub, Event::ChatAnswered, Closed::Unanswered);
        }
        Some(On::Thread { .. }) => counted(hub, Event::ThreadWaitEnded, super::peer::WaitEnded::Abandoned),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::chat::team::control::clients;

    fn boxed(hub: &Hub) {
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        for id in ["thread-u", "thread-x", "thread-r", "thread-p"] {
            let other = BotConfig { thread_of: Some("b1".into()), ..bot(id, "Mika", "/tmp") };
            hub.store.save_bot(&other).expect("saved");
        }
        let tasks = json!([
            {"id": "i1", "title": "Docs", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
                "thread": "thread-1"},
            {"id": "u", "title": "Mine", "brief": "x", "status": "working", "order": 2, "createdAt": 0,
                "thread": "thread-u", "source": {"kind": "user"}},
            {"id": "x", "title": "From X", "brief": "x", "status": "working", "order": 3, "createdAt": 0,
                "thread": "thread-x", "source": {"kind": "user"},
                "startedBy": {"client": "x", "label": "App X", "level": "ask", "from": "app:x"}},
            {"id": "r", "title": "Nightly", "brief": "x", "status": "working", "order": 4, "createdAt": 0,
                "thread": "thread-r", "source": {"kind": "routine", "id": "n", "run": "n1"}},
            {"id": "p", "title": "Plan", "brief": "x", "status": "working", "order": 5, "createdAt": 0,
                "thread": "thread-p", "source": {"kind": "user"}, "kind": "plan"},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        clients::let_in(&hub.store, &["x"], &[]);
    }

    fn waiting(hub: &Hub) {
        hub.work
            .questions
            .locked()
            .insert("thread-1".into(), Waiting { task: "i1".into(), on: On::Chat(Question::new("thread-1")) });
    }

    #[test]
    fn a_thread_on_work_asks_one_question_at_a_time_and_a_run_or_a_plan_never() {
        let hub = hub();
        boxed(&hub);
        let category = |thread: &str, question: &str| {
            let error = put(&hub, thread, &json!({"question": question})).expect_err("refused");
            error.downcast_ref::<Refused>().map(|refused| refused.category)
        };
        assert_eq!(category("thread-1", " "), Some("invalid"));
        assert_eq!(category("thread-r", "which?"), Some("not_handed_out"), "a routine's run");
        assert_eq!(category("thread-p", "which?"), Some("not_handed_out"), "a plan thread");
        assert_eq!(category("b1", "which?"), Some("not_handed_out"), "a bot's own chat");
        waiting(&hub);
        assert!(waits(&hub, "thread-1"), "its task waits for the answer");
        assert_eq!(category("thread-1", "which?"), Some("busy"));
    }

    #[tokio::test]
    async fn the_answer_goes_to_the_thread_as_a_message_and_closes_its_question() {
        let hub = hub();
        boxed(&hub);
        waiting(&hub);
        let answered =
            answer(&hub, "b1", &json!({"thread": "i1", "answer": " The staging one. "})).await.expect("answered");
        assert_eq!(answered["status"], "working");
        assert!(!waits(&hub, "thread-1"), "answered once");
        let docs = tasks::load(&hub.store, "b1").into_iter().find(|i| i.id == "i1").expect("task");
        assert_eq!(docs.relayed, ["The staging one."], "passed on as tell_thread's words");

        let more = answer(&hub, "b1", &json!({"thread": "i1", "answer": "Prod after all."})).await.expect("told");
        assert_eq!(more["status"], "working", "words after the answer go on as told");

        let refused = answer(&hub, "b1", &json!({"thread": "u", "answer": "x"})).await.expect_err("the user's");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("users"));
    }

    /// The chat answers what a thread of the user's or an app's asked, once, and can't tell it anything else.
    #[tokio::test]
    async fn a_thread_the_user_or_an_app_started_gets_its_answer_and_nothing_more() {
        let hub = hub();
        boxed(&hub);
        for (thread, task) in [("thread-u", "u"), ("thread-x", "x")] {
            hub.work
                .questions
                .locked()
                .insert(thread.into(), Waiting { task: task.into(), on: On::Chat(Question::new(thread)) });
            let for_user = json!({"thread": task, "answer": "A", "forUser": true});
            let refused = answer(&hub, "b1", &for_user).await.expect_err("their card is theirs");
            assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("users"));
            let said = json!({"thread": task, "answer": "Staging."});
            answer(&hub, "b1", &said).await.expect("answered");
            assert!(!waits(&hub, thread));
            let refused = answer(&hub, "b1", &said).await.expect_err("its question is answered");
            assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("users"));
        }
    }

    #[test]
    fn an_apps_question_carries_the_stricter_of_its_level_and_its_turns() {
        let hub = hub();
        boxed(&hub);
        let owner = hub.store.bot("b1").expect("read").expect("b1").config;
        let tasks = tasks::load(&hub.store, "b1");
        let of = |id: &str| tasks.iter().find(|t| t.id == id).expect("task");
        assert_eq!(level(&hub, "thread-u", &owner, of("u")).expect("sent").access(), codync_network::Access::Allow);
        assert_eq!(level(&hub, "thread-x", &owner, of("x")).expect("sent").access(), codync_network::Access::Ask);
        // The user's thread, handling an app's message: what it asks carries that message's level.
        hub.ceilings.hold("thread-u", Hold::message(codync_network::Access::Auto));
        assert_eq!(level(&hub, "thread-u", &owner, of("u")).expect("sent").access(), codync_network::Access::Auto);
        // This computer's own row holds the chat's turn on its threads' questions, not on an app's.
        let row = |id: &str| level(&hub, &format!("thread-{id}"), &owner, of(id));
        hub.ceilings.hold("thread-u", Hold::FREE);
        access::set_local(&hub.store, Level::Ask).expect("saved");
        assert_eq!(row("u").expect("sent"), Hold::FREE.with_row(codync_network::Access::Ask));
        access::set_local(&hub.store, Level::Deny).expect("saved");
        let refused = row("u").expect_err("closed");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("local_rule"));
        assert_eq!(row("x").expect("sent").access(), codync_network::Access::Ask);
        // An app disconnected while its thread works asks nothing more.
        clients::let_in(&hub.store, &[], &[]);
        let refused = level(&hub, "thread-x", &owner, of("x")).expect_err("no longer let in");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("denied"));
    }

    /// Only the user's own message, in their chat with the bot, answers their card: a turn the host started has none,
    /// nor has a group chat's (whoever wrote there). A thread waiting on its card doesn't take a plain answer as if it
    /// reached it; one waiting without a card (a usage limit) does.
    #[tokio::test]
    async fn a_card_is_answered_for_the_user_only_on_their_word() {
        use crate::store::{EntryKind, GROUP_CHAT_PREFIX, Lane};
        let hub = hub();
        boxed(&hub);
        let group = format!("{GROUP_CHAT_PREFIX}g1.b1");
        hub.store.save_bot(&BotConfig { thread_of: Some("b1".into()), ..bot(&group, "Mika", "/tmp") }).expect("saved");
        let category = async |chat: &str, args: Value| {
            let error = answer(&hub, chat, &args).await.expect_err("refused");
            error.downcast_ref::<Refused>().map(|refused| refused.category)
        };
        let for_user = json!({"thread": "i1", "answer": "A", "forUser": true});
        let plain = json!({"thread": "i1", "answer": "A"});
        assert_eq!(category("b1", for_user.clone()).await, Some("no_users_word"), "no message of the user's this turn");
        hub.set_runtime("thread-1", |r| r.status = crate::hub::BotStatus::NeedsYou);
        answer(&hub, "b1", &plain).await.expect("no card: the words go on as told");
        let card = json!({"decision": true, "status": "pending", "thread": {"id": "thread-1"}});
        hub.add_entry(&Lane::main("b1"), EntryKind::Notice, 1, &card).expect("the thread's card");
        assert_eq!(category("b1", plain).await, Some("awaits_user"));
        hub.set_runtime(&group, |r| r.message = Some("m0".into()));
        assert_eq!(category(&group, for_user.clone()).await, Some("no_users_word"), "a group chat's message");
        hub.set_runtime("b1", |r| r.message = Some("m1".into()));
        assert_eq!(category("b1", for_user).await, Some("no_card"), "its thread has no actor, so no card");
    }

    #[tokio::test]
    async fn a_question_the_chat_couldnt_start_on_closes_and_its_thread_hears_so() {
        let hub = hub();
        boxed(&hub);
        let x = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "x").expect("task");
        let row = add_row(&hub, "b1", &x).expect("a row");
        let asked = Question { row: Some(row.clone()), ..Question::new("thread-x") };
        let wait = Waiting { task: "x".into(), on: On::Chat(asked.clone()) };
        hub.work.questions.locked().insert("thread-x".into(), wait);
        unheard(&hub, &Question::new("thread-x"));
        assert!(waits(&hub, "thread-x"), "an earlier question's turn leaves this one open");
        unheard(&hub, &asked);
        assert!(!waits(&hub, "thread-x"));
        assert_eq!(hub.store.entry(&row).expect("the row").data[ROW]["status"], "failed");
        let told = hub.store.history("thread-x", i64::MAX, 5).expect("read");
        assert!(told.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("no answer comes"))));
        // A late start or answer doesn't bring it back.
        taken(&hub, &asked, None);
        assert_eq!(hub.store.entry(&row).expect("the row").data[ROW]["status"], "failed");
        // One of a task the chat handed out has no row, and closes all the same.
        let own = Question::new("thread-1");
        let wait = Waiting { task: "i1".into(), on: On::Chat(own.clone()) };
        hub.work.questions.locked().insert("thread-1".into(), wait);
        unheard(&hub, &own);
        assert!(!waits(&hub, "thread-1"));
    }

    #[test]
    fn an_open_question_goes_with_its_task() {
        let hub = hub();
        waiting(&hub);
        forget(&hub, "thread-1");
        assert!(!waits(&hub, "thread-1"));
    }
}
