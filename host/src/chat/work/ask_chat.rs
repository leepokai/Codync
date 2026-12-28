//! A thread asks its bot a question (`ask_chat`): a message of their conversation
//! (docs/features/conversations.md#who-talks-from-where). Asynchronous, as all talk between agents is
//! (docs/architecture/conversation-runtime.md): the call hands the question over and returns at once. It goes to the
//! bot's side session in the conversation the task came from (one of two bots'), else in the (bot, thread)
//! conversation, opened when the bot handed the task out or here for a thread the user or an outside app started
//! (`team::conversation::handed`). That side session, a fork of the bot's chat, answers from what it knows: its final
//! message is the answer ([`answered`]), which reaches the thread as a message (`tell_thread`'s `now`), at its next
//! step or as a turn of its own. A thread whose turn ends while its newest question is open waits for it: its task
//! isn't over (`agent::bot` holds it, `Held::Question`). A thread may ask again before an answer came: the newest
//! question is the one it waits for, and an earlier one's late answer still reaches it as words. What only the user
//! can decide, the side session says so and the thread asks them itself (`request_decision`). An app's question
//! carries the app's level, and the side session's turn is held to it (docs/plans/trust-domains.md); the bot's own
//! chat never is. The bot's chat and the thread each show a capsule for it ([`add_rows`]).

use super::level as msg_level;
use super::tasks::{self, Kind, Task};
use super::tell::{self, Ended, Passed, Words};
use super::thread::Refused;
use super::{MAX_BRIEF, prompts};
use crate::LockExt;
use crate::access::{self, Level};
use crate::analytics::{self, Event};
use crate::chat::team::conversation::{self, Lead, Link};
use crate::chat::team::{Hold, RequestStatus};
use crate::hub::Hub;
use crate::prompt::Tag;
use crate::store::{BotConfig, EntryKind, Lane};
use anyhow::Result;
use codync_network::Access;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// The thread's tool.
pub const TOOL: &str = "ask_chat";

/// A question a thread put to its bot, which the bot's side session's turn on it follows; the newest a thread asked is
/// what its task waits on between turns (`Work::questions`, by thread).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    thread: String,
    /// The task it asked in.
    task: String,
    /// Tells it from the thread's next one.
    id: String,
    /// Its capsules, in the bot's chat and in the thread.
    rows: Vec<String>,
}

impl Question {
    fn new(thread: &str, task: &str) -> Self {
        Self {
            thread: thread.to_owned(),
            task: task.to_owned(),
            id: uuid::Uuid::new_v4().to_string(),
            rows: Vec::new(),
        }
    }
}

/// Puts `task`'s question in `conversation` on show: a capsule in `owner`'s chat, and one in `thread`.
fn add_rows(hub: &Hub, owner: &BotConfig, thread: &str, task: &Task, conversation: &str) -> Vec<String> {
    let app = task.started_by.as_ref().map(|by| by.label.as_str());
    let (asked_by, asked) = (format!("Asked by {}", task.title), format!("Asked {}", owner.name));
    let lead = Some(Lead::Asked);
    let here = Link { conversation, name: &task.title, incoming: true, lead, app, text: &asked_by };
    let there = Link { conversation, name: &owner.name, incoming: false, lead, app: None, text: &asked };
    [
        conversation::link(hub, &owner.id, hub.store.max_turn(&owner.id) + 1, &here),
        conversation::link(hub, thread, hub.store.max_turn(thread), &there),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Writes `question` into `conversation` as `thread`'s words, kept at the level they carry: whoever reads them there
/// later is held as far.
fn say(hub: &Hub, conversation: &str, thread: &str, question: &str, carried: Access) {
    let mut data = json!({"text": question, "final": true, "author": thread});
    if carried.is_ceiling() {
        msg_level::stamp(&mut data, carried);
    }
    super::thread_reply::sign(hub, thread, &mut data);
    let turn = hub.store.max_turn(conversation) + 1;
    if hub.add_entry(&Lane::main(conversation), EntryKind::Agent, turn, &data).is_none() {
        tracing::warn!(thread, "couldn't show a thread's question in its conversation");
    }
}

/// Shows on its `rows` where a question stands; one that is over stays so.
fn show(hub: &Hub, rows: &[String], status: RequestStatus) {
    let over = |now| !matches!(now, RequestStatus::Queued | RequestStatus::Sent);
    for row in rows {
        conversation::mark(hub, row, status, over);
    }
}

/// The side session's turn for `question` runs. A quick answer may be in already.
pub fn taken(hub: &Hub, question: &Question) {
    show(hub, &question.rows, RequestStatus::Sent);
}

/// The side session's turn for `question` never started, failed, was stopped or said nothing. Unless it is no longer
/// the question its thread waits for, the thread stops waiting for an answer and hears why.
pub fn unheard(hub: &Arc<Hub>, question: &Question) {
    let thread = question.thread.as_str();
    // Its capsules close whether or not a newer question replaced it as the one the thread waits for.
    show(hub, &question.rows, RequestStatus::Failed);
    let task = question.task.as_str();
    let Some(bot) = hub.store.bot(thread).ok().flatten().map(|row| row.config.owner().to_owned()) else { return };
    let close = || {
        if close_open(hub, question) {
            Ok(())
        } else {
            Err(Refused::error(REPLACED, "it waits for another".to_owned()))
        }
    };
    let text = "Your chat's turn on your question was stopped, failed or ended without an answer, so no answer comes. \
                Go on without it.";
    let words = Words { text, now: true, passed: Passed::Told, ended: Ended::Refuse, hold: Hold::FREE };
    if let Err(error) = tell::tell_closing(hub, &bot, task, &words, close) {
        if analytics::category(&error) != REPLACED {
            tracing::warn!(task, error = format!("{error:#}"), "couldn't tell a thread its question wasn't heard");
        }
        return;
    }
    counted(hub, Event::ChatAnswered, Closed::Unanswered);
}

/// At host start: the questions the last process left open are gone with it, and their capsules say so.
pub fn expire(hub: &Hub) {
    match hub.store.open_asks() {
        Ok(rows) => rows.into_iter().for_each(|row| show(hub, &[row.id], RequestStatus::Failed)),
        Err(error) => {
            crate::analytics::errors::host_error!(hub, "couldn't read the threads' open questions", error: &error);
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
    /// The bot's side session's answer reached the thread.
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

/// Puts `thread`'s question to its bot's side session in their conversation, open until it is answered or its task
/// ends. A question asked before it was answered is replaced as the one the thread waits for.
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
    // A task from a conversation asks there: that is where the bot knows what it was for. Any other asks in the
    // thread's own conversation with its bot.
    let conversation = task.chat.group().filter(|g| conversation::get(&hub.store, &g.id).is_some());
    let group = match conversation {
        Some(group) => group.id.clone(),
        None => conversation::handed(hub, &owner.id, thread, &task.id)?.id,
    };
    let mut asked = Question::new(thread, &task.id);
    hub.work.questions.locked().insert(thread.to_owned(), asked.clone());
    asked.rows = add_rows(hub, &owner, thread, &task, &group);
    if !keep_rows(hub, &asked) {
        show(hub, &asked.rows, RequestStatus::Failed);
        return Err(Refused::error("ended", "your task ended: nothing was asked".to_owned()));
    }
    say(hub, &group, thread, question, hold.without_row());
    let prompt = prompts::question(&task, question);
    crate::chat::group::speak::question(hub, &group, &owner.id, prompt, task.hops, hold, asked);
    msg_level::record_cross_domain(hub, task.started_by.as_ref(), None, "ask_chat", Level::of(hold.carried), "sent");
    Ok(())
}

fn not_handed_out() -> anyhow::Error {
    let why = "ask_chat is for a thread working for its bot's chat, the user or an app: here, say what you need in \
               your message, or call request_decision when the user must choose";
    Refused::error("not_handed_out", why.to_owned())
}

/// What holds the chat's turn on the question of `thread`, on `task` of `owner`'s: the stricter of what its turn carries
/// and what the access rules let its app do with the bot now, or for this computer's own thread its row. Refused where
/// they let it send nothing, or where the bot's agent can't be held to it.
fn level(hub: &Hub, thread: &str, owner: &BotConfig, task: &Task) -> Result<Hold> {
    let by = task.started_by.as_ref();
    let domain = msg_level::domain_on_owner(hub, owner, by);
    let row = msg_level::own_row(hub, &[by]);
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

/// Why [`unheard`] tells a thread nothing: the question isn't, or is no longer, the one it waits for.
const REPLACED: &str = "replaced";

/// Ends the wait of `question`'s thread, when this is still the question it waits for.
fn close_open(hub: &Hub, question: &Question) -> bool {
    let mut questions = hub.work.questions.locked();
    let open = questions.get(&question.thread) == Some(question);
    if open {
        questions.remove(&question.thread);
    }
    open
}

/// `asked`, now with its capsules, stays the question its thread waits for, unless the thread asked a newer one meanwhile.
/// False once nothing waits there: its task ended.
fn keep_rows(hub: &Hub, asked: &Question) -> bool {
    let mut questions = hub.work.questions.locked();
    let Some(open) = questions.get_mut(&asked.thread) else { return false };
    if open.id == asked.id {
        *open = asked.clone();
    }
    true
}

/// The bot's side session answered `question` with `text`, its final message: the answer goes to the thread as words
/// passed on, at its next step, at `held`, the level of the turn that answered (`Ceilings::answers_at`). It closes the
/// thread's wait when this is still the question it waits for; an earlier question's late answer reaches it all the same.
pub fn answered(hub: &Arc<Hub>, question: &Question, text: &str, held: Access) {
    let thread = question.thread.as_str();
    let Some(bot) = hub.store.bot(thread).ok().flatten().map(|row| row.config.owner().to_owned()) else { return };
    let mut closed = false;
    let close = || {
        closed = close_open(hub, question);
        Ok(())
    };
    let answer = answer_of(text);
    let hold = Hold::message(held);
    let words = Words { text: &answer, now: true, passed: Passed::Told, ended: Ended::Refuse, hold };
    let told = tell::tell_closing(hub, &bot, &question.task, &words, close);
    show(hub, &question.rows, if told.is_ok() { RequestStatus::Completed } else { RequestStatus::Failed });
    if let Err(error) = told {
        tracing::warn!(task = question.task, error = format!("{error:#}"), "couldn't give a thread its chat's answer");
        return;
    }
    if closed {
        counted(hub, Event::ChatAnswered, Closed::Answered);
    }
    let by = tasks::load(&hub.store, &bot).into_iter().find(|t| t.id == question.task).and_then(|t| t.started_by);
    msg_level::record_cross_domain(hub, None, by.as_ref(), "answer", Level::of(held), "sent");
}

/// The answer in the side session's final message `said`: without the conclusion its prompt asks it for
/// (`team::conclusion::ask`), which is for the bot's own chat, unless that is all it said.
fn answer_of(said: &str) -> String {
    let (open, close) = (Tag::Conclusion.open(), Tag::Conclusion.close());
    let block = said.rfind(&open).and_then(|start| Some((start, start + said[start..].find(&close)? + close.len())));
    let Some((start, end)) = block else { return said.trim().to_owned() };
    let rest = format!("{}{}", &said[..start], &said[end..]);
    if rest.trim().is_empty() {
        said[start + open.len()..end - close.len()].trim().to_owned()
    } else {
        rest.trim().to_owned()
    }
}

/// `thread`'s task ended or was set aside: its open question goes unanswered.
pub(super) fn forget(hub: &Hub, thread: &str) {
    let Some(question) = hub.work.questions.locked().remove(thread) else { return };
    show(hub, &question.rows, RequestStatus::Failed);
    counted(hub, Event::ChatAnswered, Closed::Unanswered);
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
        hub.work.questions.locked().insert("thread-1".into(), Question::new("thread-1", "i1"));
    }

    #[test]
    fn a_thread_on_work_asks_and_a_run_or_a_plan_never() {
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
    }

    #[test]
    fn an_apps_question_carries_the_stricter_of_its_level_and_its_turns() {
        let hub = hub();
        boxed(&hub);
        let owner = hub.store.bot("b1").expect("read").expect("b1").config;
        let tasks = tasks::load(&hub.store, "b1");
        let of = |id: &str| tasks.iter().find(|t| t.id == id).expect("task");
        assert_eq!(level(&hub, "thread-u", &owner, of("u")).expect("sent").access(), Access::Allow);
        assert_eq!(level(&hub, "thread-x", &owner, of("x")).expect("sent").access(), Access::Ask);
        // The user's thread, handling an app's message: what it asks carries that message's level.
        hub.ceilings.hold("thread-u", Hold::message(Access::Auto));
        assert_eq!(level(&hub, "thread-u", &owner, of("u")).expect("sent").access(), Access::Auto);
        // This computer's own row holds the chat's turn on its threads' questions, not on an app's.
        let row = |id: &str| level(&hub, &format!("thread-{id}"), &owner, of(id));
        hub.ceilings.hold("thread-u", Hold::FREE);
        access::set_local(&hub.store, Level::Ask).expect("saved");
        assert_eq!(row("u").expect("sent"), Hold::FREE.with_row(Access::Ask));
        access::set_local(&hub.store, Level::Deny).expect("saved");
        let refused = row("u").expect_err("closed");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("local_rule"));
        assert_eq!(row("x").expect("sent").access(), Access::Ask);
        // An app disconnected while its thread works asks nothing more.
        clients::let_in(&hub.store, &[], &[]);
        let refused = level(&hub, "thread-x", &owner, of("x")).expect_err("no longer let in");
        assert_eq!(refused.downcast_ref::<Refused>().map(|r| r.category), Some("denied"));
    }

    #[test]
    fn a_question_is_a_message_of_the_conversation_at_the_level_it_carries() {
        let hub = hub();
        boxed(&hub);
        let said = |conversation: &str| {
            let said = hub.store.messages_after(&Lane::main(conversation), 0, 10).expect("read");
            said.last().expect("the question").data.clone()
        };
        let own = conversation::handed(&hub, "b1", "thread-1", "i1").expect("opened").id;
        say(&hub, &own, "thread-1", "Which folder?", Access::Allow);
        let first = said(&own);
        assert_eq!((&first["text"], &first["author"]), (&json!("Which folder?"), &json!("thread-1")));
        assert_eq!(first.get(msg_level::FIELD), None, "held by nothing");
        say(&hub, &own, "thread-1", "And which file?", Access::Ask);
        assert_eq!(said(&own)[msg_level::FIELD], "ask");
        // No client lists a thread among the bots: the message says whose it is.
        let from = &first[super::super::peer::FROM];
        assert_eq!((&from["taskId"], &from["title"], &from["botId"]), (&json!("i1"), &json!("Docs"), &json!("b1")));
    }

    #[tokio::test]
    async fn a_question_the_chat_couldnt_start_on_closes_and_its_thread_hears_so() {
        let hub = hub();
        boxed(&hub);
        let x = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "x").expect("task");
        let owner = hub.store.bot("b1").expect("read").expect("b1").config;
        let rows = add_rows(&hub, &owner, "thread-x", &x, "talk");
        let status = || rows.iter().map(|row| hub.store.entry(row).expect("a row").data["conversation"].clone());
        assert_eq!(rows.len(), 2, "one in the chat, one in the thread");
        let chat = status().next().expect("the chat's");
        assert_eq!(
            (&chat["name"], &chat["lead"], &chat["incoming"]),
            (&json!("From X"), &json!("asked"), &json!(true))
        );
        assert_eq!(chat["app"]["label"], "App X");
        let asked = Question { rows: rows.clone(), ..Question::new("thread-x", "x") };
        let wait = asked.clone();
        hub.work.questions.locked().insert("thread-x".into(), wait);
        unheard(&hub, &Question::new("thread-x", "x"));
        assert!(waits(&hub, "thread-x"), "an earlier question's turn leaves this one open");
        unheard(&hub, &asked);
        assert!(!waits(&hub, "thread-x"));
        assert!(status().all(|row| row["status"] == "failed"));
        let told = hub.store.history("thread-x", i64::MAX, 5).expect("read");
        assert!(told.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("no answer comes"))));
        // A late start or answer doesn't bring it back.
        taken(&hub, &asked);
        assert!(status().all(|row| row["status"] == "failed"));
        // One without capsules closes all the same.
        let own = Question::new("thread-1", "i1");
        let wait = own.clone();
        hub.work.questions.locked().insert("thread-1".into(), wait);
        unheard(&hub, &own);
        assert!(!waits(&hub, "thread-1"));
    }

    /// A thread that asks again while its first question closes unheard goes on waiting for the second, and isn't told
    /// that no answer comes.
    #[tokio::test]
    async fn a_question_asked_while_the_last_one_closes_unheard_stays_open() {
        let hub = hub();
        boxed(&hub);
        let (first, second) = (Question::new("thread-1", "i1"), Question::new("thread-1", "i1"));
        hub.work.questions.locked().insert("thread-1".into(), first.clone());
        let (closing, handle) = (hub.clone(), tokio::runtime::Handle::current());
        super::super::with_boxes_held(&hub, || {
            let closes = std::thread::spawn(move || {
                let _runtime = handle.enter();
                unheard(&closing, &first);
            });
            // It is on its way to the thread, which the box's lock keeps it from.
            std::thread::sleep(std::time::Duration::from_millis(100));
            hub.work.questions.locked().insert("thread-1".into(), second.clone());
            closes
        })
        .join()
        .expect("closed");
        assert_eq!(hub.work.questions.locked().get("thread-1"), Some(&second), "it waits for the newer one");
        assert!(hub.store.history("thread-1", i64::MAX, 5).expect("read").is_empty(), "and isn't told otherwise");
    }

    /// Two questions asked at once: the earlier one's capsules, shown late, don't make it the one the thread waits for.
    #[test]
    fn a_questions_late_capsules_leave_the_newer_question_open() {
        let hub = hub();
        let earlier = Question { rows: vec!["row-1".into()], ..Question::new("thread-1", "i1") };
        let newer = Question::new("thread-1", "i1");
        hub.work.questions.locked().insert("thread-1".into(), newer.clone());
        assert!(keep_rows(&hub, &earlier), "its task goes on");
        assert_eq!(hub.work.questions.locked().get("thread-1"), Some(&newer));
        let shown = Question { rows: vec!["row-2".into()], ..newer };
        assert!(keep_rows(&hub, &shown));
        assert_eq!(hub.work.questions.locked().get("thread-1"), Some(&shown), "its own capsules are kept");
        forget(&hub, "thread-1");
        assert!(!keep_rows(&hub, &shown), "its task ended");
    }

    /// The side session's answer goes to the thread as words and closes its wait; an earlier question's late answer
    /// reaches it all the same, and leaves the newest one open.
    #[tokio::test]
    async fn an_answer_reaches_its_thread_and_closes_only_its_own_question() {
        let hub = hub();
        boxed(&hub);
        let x = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "x").expect("task");
        let owner = hub.store.bot("b1").expect("read").expect("b1").config;
        let shown =
            || Question { rows: add_rows(&hub, &owner, "thread-x", &x, "talk"), ..Question::new("thread-x", "x") };
        let (earlier, newest) = (shown(), shown());
        let wait = newest.clone();
        hub.work.questions.locked().insert("thread-x".into(), wait);
        let status =
            |q: &Question| hub.store.entry(&q.rows[0]).expect("the row").data["conversation"]["status"].clone();
        answered(&hub, &earlier, " The staging one. ", Access::Allow);
        assert!(waits(&hub, "thread-x"), "the newest question still waits");
        assert_eq!(status(&earlier), json!("completed"));
        answered(&hub, &newest, "Prod after all.", Access::Allow);
        assert!(!waits(&hub, "thread-x"), "answered");
        assert_eq!(status(&newest), json!("completed"));
        let told = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "x").expect("task").relayed;
        assert_eq!(told, ["The staging one.", "Prod after all."], "both passed on as words");
    }

    #[test]
    fn an_answer_leaves_out_the_conclusion_meant_for_the_chat() {
        let (open, close) = (Tag::Conclusion.open(), Tag::Conclusion.close());
        assert_eq!(answer_of(" Staging. "), "Staging.");
        assert_eq!(answer_of(&format!("Staging.\n\n{open}It asked which branch.{close}")), "Staging.");
        assert_eq!(answer_of(&format!("{open} Staging. {close}")), "Staging.", "all it said");
        assert_eq!(answer_of(&format!("Staging. {open}unclosed")), format!("Staging. {open}unclosed"));
    }

    #[test]
    fn an_open_question_goes_with_its_task() {
        let hub = hub();
        waiting(&hub);
        forget(&hub, "thread-1");
        assert!(!waits(&hub, "thread-1"));
    }
}
