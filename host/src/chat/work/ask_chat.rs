//! A task's thread asks the bot that handed it out a question (`ask_chat`), `tell_thread`'s `reply` the other way round.
//! Asynchronous, as all talk between agents is (docs/architecture/conversation-runtime.md): the call hands the question
//! over and returns at once. The question is a turn of its own in the bot's chat (`Cmd::TaskAnswer`, as a thread's
//! answer is), which answers it with `answer_thread` from what it knows; the answer reaches the thread as a message
//! (`tell_thread`'s `now`), at its next step or as a turn of its own. A thread whose turn ends while its question is
//! open waits for it: its task isn't over (`agent::bot` holds it, `Held::Question`). What only the user can decide, the
//! chat says so and the thread asks them itself (`request_decision`): a host-started turn can't put a card in front of
//! them. Only for the bot's own tasks; one question at a time a thread. A thread's choice card waiting for the user, the
//! chat answers with `answer_thread`'s `forUser`, only on the user's word in their message this turn (`Cmd::AnswerForUser`).

use super::tasks;
use super::tell::{self, Ended, Passed, Words};
use super::thread::Refused;
use super::{MAX_BRIEF, prompts};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::BotConfig;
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
    Chat,
    /// Another thread (`tell_thread`'s `reply`, `super::peer`): that thread, its task and the task's title.
    Thread { thread: String, task: String, title: String },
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
        "description": "Ask the bot that gave you this task (your chat) a question while you work: what it or the user meant, a choice within the task, a fact you can't find yourself. Use it instead of stopping or guessing on something that matters: your chat answers from what it knows, and when only the user can decide, it says so and you ask them with request_decision. The call hands the question over and returns at once; it never waits. The answer comes to you later as a message from your chat. Go on with what doesn't depend on it, or end your turn: your task waits for the answer and goes on with it. Only in a task your chat handed out.",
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
    tokio::task::spawn_blocking(move || put(&h, &t, &a))
        .await?
        .inspect_err(|_| counted(hub, Event::ChatAsked, Asked::Refused))?;
    counted(hub, Event::ChatAsked, Asked::Asked);
    Ok(json!({"asked": true, "note": ASKED_NOTE}))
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
    let task = cfg.as_ref().and_then(|cfg| super::task_of(&hub.store, cfg)).filter(|task| task.source.is_bot());
    let (Some(cfg), Some(task)) = (cfg, task) else {
        let why = "ask_chat is for a task your chat handed out: here, say what you need in your message, or call \
                   request_decision when the user must choose";
        return Err(Refused::error("not_handed_out", why.to_owned()));
    };
    {
        let mut questions = hub.work.questions.locked();
        if questions.contains_key(thread) {
            let why = "a question of yours waits for its answer already: it comes to you as a message";
            return Err(Refused::error("busy", why.to_owned()));
        }
        questions.insert(thread.to_owned(), Waiting { task: task.id.clone(), on: On::Chat });
    }
    let prompt = prompts::question(&task.title, &task.id, question);
    let access = hub.ceilings.access(thread);
    // A task from a conversation asks there: that is where the bot knows what it was for.
    let conversation = task.chat.group().filter(|g| crate::chat::team::conversation::get(&hub.store, &g.id).is_some());
    if let Some(group) = conversation {
        crate::chat::group::speak::question(hub, &group.id, cfg.owner(), prompt, task.hops, access);
        return Ok(());
    }
    hub.send_cmd(cfg.owner(), Cmd::TaskAnswer { prompt, hops: task.hops, access })
        .inspect_err(|_| drop(hub.work.questions.locked().remove(thread)))?;
    Ok(())
}

/// Whether `thread` has a question no one answered yet, to its chat, another thread or, from a routine's run, another
/// bot (`run_reply`): its task waits for the answer.
pub fn waits(hub: &Hub, thread: &str) -> bool {
    hub.work.questions.locked().contains_key(thread) || super::run_reply::waits(hub, thread)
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
    super::tools::the_bots(hub, bot, id)?;
    let thread = tasks::thread_of_task(&hub.store, bot, id);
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
    let is_open = |w: &Waiting| w.task == id && matches!(w.on, On::Chat);
    let asked = thread.as_ref().is_some_and(|thread| hub.work.questions.locked().get(thread).is_some_and(is_open));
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
    let mut open = false;
    let close = || {
        let mut questions = hub.work.questions.locked();
        open = thread
            .as_ref()
            .is_some_and(|thread| questions.get(thread).is_some_and(is_open) && questions.remove(thread).is_some());
    };
    let words = Words { text: answer, now: true, passed: Passed::Told, ended: Ended::Refuse, level };
    let status = tell::tell_closing(hub, bot, id, &words, close)?.status();
    if open {
        counted(hub, Event::ChatAnswered, Closed::Answered);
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
        Some(On::Chat) => counted(hub, Event::ChatAnswered, Closed::Unanswered),
        Some(On::Thread { .. }) => counted(hub, Event::ThreadWaitEnded, super::peer::WaitEnded::Abandoned),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    fn boxed(hub: &Hub) {
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let thread = BotConfig { thread_of: Some("b1".into()), ..bot("thread-1", "Mika", "/tmp") };
        hub.store.save_bot(&thread).expect("saved");
        let user = BotConfig { thread_of: Some("b1".into()), ..bot("thread-u", "Mika", "/tmp") };
        hub.store.save_bot(&user).expect("saved");
        let tasks = json!([
            {"id": "i1", "title": "Docs", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
                "thread": "thread-1"},
            {"id": "u", "title": "Mine", "brief": "x", "status": "working", "order": 2, "createdAt": 0,
                "thread": "thread-u", "source": {"kind": "user"}},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
    }

    fn waiting(hub: &Hub) {
        hub.work.questions.locked().insert("thread-1".into(), Waiting { task: "i1".into(), on: On::Chat });
    }

    #[test]
    fn only_a_handed_out_task_asks_and_one_question_at_a_time() {
        let hub = hub();
        boxed(&hub);
        let category = |thread: &str, question: &str| {
            let error = put(&hub, thread, &json!({"question": question})).expect_err("refused");
            error.downcast_ref::<Refused>().map(|refused| refused.category)
        };
        assert_eq!(category("thread-1", " "), Some("invalid"));
        assert_eq!(category("thread-u", "which?"), Some("not_handed_out"), "the user is in that thread");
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

    #[test]
    fn an_open_question_goes_with_its_task() {
        let hub = hub();
        waiting(&hub);
        forget(&hub, "thread-1");
        assert!(!waits(&hub, "thread-1"));
    }
}
