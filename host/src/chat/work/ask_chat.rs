//! A task's thread asks the bot that handed it out a question (`ask_chat`), `tell_thread`'s `reply` the other way round.
//! Asynchronous, as all talk between agents is (docs/architecture/conversation-runtime.md): the call hands the question
//! over and returns at once. The question is a turn of its own in the bot's chat (`Cmd::TaskAnswer`, as a thread's
//! answer is), which answers it with `answer_thread` from what it knows; the answer reaches the thread as a message
//! (`tell_thread`'s `now`), at its next step or as a turn of its own. A thread whose turn ends while its question is
//! open waits for it: its task isn't over (`agent::bot` holds it, `Held::Question`). What only the user can decide, the
//! chat says so and the thread asks them itself (`request_decision`): a host-started turn can't put a card in front of
//! them. Only for the bot's own tasks; one question at a time a thread.

use super::tasks;
use super::tell::{self, Ended, Passed};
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

/// A thread's question its bot hasn't answered yet (`Work::questions`, by thread): the task it asked in.
pub(super) struct Waiting {
    task: String,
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

fn counted(hub: &Hub, event: Event, outcome: impl Serialize) {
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
        "description": "Answer the question one of your working threads asked you (ask_chat): your answer goes to it as a message, and it goes on with it. Answer from what you know (this chat, your memory, the files); what only the user can decide (a permission, their own preference), say so in your answer, and the thread asks them itself.",
        "inputSchema": {"type": "object", "properties": {
            "thread": {"type": "string", "description": "The thread that asked: the taskId of the task it works on."},
            "answer": {"type": "string", "description": "Your answer, as the thread should read it."},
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
        questions.insert(thread.to_owned(), Waiting { task: task.id.clone() });
    }
    let prompt = prompts::question(&task.title, &task.id, question);
    hub.send_cmd(cfg.owner(), Cmd::TaskAnswer { prompt, hops: task.hops })
        .inspect_err(|_| drop(hub.work.questions.locked().remove(thread)))?;
    Ok(())
}

/// Whether `thread` has a question its chat hasn't answered yet: its task waits for the answer.
pub fn waits(hub: &Hub, thread: &str) -> bool {
    hub.work.questions.locked().contains_key(thread)
}

/// `answer_thread {thread, answer}` from `bot`'s chat: it goes to the thread as words passed on, at its next step or as
/// a turn of its own (never to a thread whose task ended: the answer came too late for it).
pub(super) fn answer(hub: &Arc<Hub>, bot: &str, args: &Value) -> Result<Value> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let invalid = |why: String| Refused::error("invalid", why);
    let id = tell::named(args)?;
    let answer = text("answer").ok_or_else(|| invalid("answer is required".into()))?;
    if answer.len() > MAX_BRIEF {
        return Err(invalid(format!("answer is at most {MAX_BRIEF} bytes")));
    }
    super::tools::the_bots(hub, bot, id)?;
    // Closed before the answer goes out: the turn it starts in the thread must not find it still open.
    let thread = tasks::load(&hub.store, bot).into_iter().find(|i| i.id == id).and_then(|task| task.thread);
    let open = thread.is_some_and(|thread| {
        let mut questions = hub.work.questions.locked();
        questions.get(&thread).is_some_and(|w| w.task == id) && questions.remove(&thread).is_some()
    });
    let status = tell::tell(hub, bot, id, answer, true, Passed::Told, Ended::Refuse)?.status();
    if open {
        counted(hub, Event::ChatAnswered, Closed::Answered);
    }
    Ok(json!({"taskId": id, "status": status}))
}

/// `thread`'s task ended or was set aside: its open question goes unanswered, and so does its open choice card.
pub(super) fn forget(hub: &Hub, thread: &str) {
    if hub.work.questions.locked().remove(thread).is_some() {
        counted(hub, Event::ChatAnswered, Closed::Unanswered);
    }
    // Its actor may be gone already: then nothing of it waits.
    let _ = hub.send_cmd(thread, Cmd::TaskOver);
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
        hub.work.questions.locked().insert("thread-1".into(), Waiting { task: "i1".into() });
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
        let answered = answer(&hub, "b1", &json!({"thread": "i1", "answer": " The staging one. "})).expect("answered");
        assert_eq!(answered["status"], "working");
        assert!(!waits(&hub, "thread-1"), "answered once");
        let docs = tasks::load(&hub.store, "b1").into_iter().find(|i| i.id == "i1").expect("task");
        assert_eq!(docs.relayed, ["The staging one."], "passed on as tell_thread's words");

        let more = answer(&hub, "b1", &json!({"thread": "i1", "answer": "Prod after all."})).expect("told");
        assert_eq!(more["status"], "working", "words after the answer go on as told");

        let refused = answer(&hub, "b1", &json!({"thread": "u", "answer": "x"})).expect_err("the user's");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("users"));
    }

    #[test]
    fn an_open_question_goes_with_its_task() {
        let hub = hub();
        waiting(&hub);
        forget(&hub, "thread-1");
        assert!(!waits(&hub, "thread-1"));
    }
}
