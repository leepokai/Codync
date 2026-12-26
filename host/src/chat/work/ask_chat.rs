//! A thread asks its bot a question (`ask_chat`): a question on their page (docs/features/conversations.md#who-talks-from-where),
//! or on the one its task came from when a fork handed it out there. The call returns at once, as all talk between
//! agents does (docs/architecture/conversation-runtime.md). The bot's fork on that page answers from what it knows, in
//! the round open there (`chat::rounds`): its final message is the answer, which reaches the thread as a message from
//! its chat at its next step, or as a turn of its own ([`told`]). A thread whose turn ends while its newest question is
//! open waits for it: its task isn't over (`agent::bot` holds it, `Held::Question`). It may ask again before an answer
//! came: the newest question is the one it waits for, and an earlier one's late answer still reaches it as words. What
//! only the user can decide, the fork says so and the thread asks them itself (`request_decision`). An app's question
//! carries the app's level, and the fork's turn is held to it (docs/plans/trust-domains.md); the bot's own chat never is.

use super::level as msg_level;
use super::tasks::{self, Kind, Task};
use super::tell::{self, Ended, Passed, Words};
use super::thread::Refused;
use super::{MAX_BRIEF, external, prompts};
use crate::access::{self, Level};
use crate::analytics::{self, Event};
use crate::chat::rounds::{self, Ask};
use crate::chat::team::conversation::{self, Side};
use crate::chat::team::{Hold, limit};
use crate::hub::Hub;
use crate::store::BotConfig;
use crate::store::rounds::{Back, Lead, Levels, Question, State, Via};
use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// How an `ask_chat` call came out: `chat_asked`'s `outcome`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Asked {
    /// Handed to the bot's chat.
    Asked,
    Refused,
}

/// How the question a thread waited for closed: `chat_answered`'s `outcome`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Closed {
    /// The answer of its bot's fork reached the thread.
    Answered,
    /// Its task ended or was set aside first.
    Unanswered,
}

pub(super) fn counted(hub: &Hub, event: Event, outcome: impl Serialize) {
    let properties = json!({"outcome": outcome});
    analytics::capture(hub, event, properties.as_object().cloned().unwrap_or_default());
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

/// Puts `thread`'s question to its bot, open until it is answered or its task ends. It replaces an earlier one as the
/// one the thread waits for.
fn put(hub: &Hub, thread: &str, args: &Value) -> Result<()> {
    let invalid = |why: &str| Refused::error("invalid", why.to_owned());
    let question = args["question"].as_str().map(str::trim).filter(|q| !q.is_empty());
    let question = question.ok_or_else(|| invalid("question is required"))?;
    if question.len() > MAX_BRIEF {
        return Err(invalid(&format!("question is at most {MAX_BRIEF} bytes")));
    }
    let cfg = hub.store.bot(thread)?.map(|row| row.config).filter(BotConfig::is_thread);
    let Some(cfg) = cfg else { return Err(not_handed_out()) };
    let owner = hub.store.bot(cfg.owner())?.map(|row| row.config);
    let (Some(owner), Some(task)) = (owner, super::task_of(&hub.store, &cfg)) else { return Err(not_handed_out()) };
    if !may_ask(&owner, &task) {
        return Err(not_handed_out());
    }
    let hold = level(hub, thread, &owner, &task)?;
    // One more round of the thread's chain, as any message (`team::hops`).
    let hops = limit::hops(hub, thread).saturating_add(1);
    limit::rounds(hub, &owner, hops).map_err(|why| Refused::error("rounds", why))?;
    // A task from a conversation asks there: that is where the bot knows what it was for. Any other asks in the
    // thread's own conversation with its bot.
    let page = task.chat.group().and_then(|group| conversation::get(&hub.store, &group.id));
    let page = page.map_or_else(|| conversation::handed(hub, &owner.id, thread, &task.id), Ok)?;
    let id = uuid::Uuid::new_v4().to_string();
    let ask = Ask {
        id: &id,
        page: &page.id,
        from: Side::Bot(&cfg),
        to: Side::Bot(&owner),
        name: &owner.name,
        text: question,
        via: Via::AskChat,
        lead: Some(Lead::Words { prompt: prompts::question(&task, question) }),
        back: Back::Own { bot: owner.id.clone(), thread: thread.to_owned(), task: task.id.clone() },
        place: None,
        serves: None,
        hops,
        levels: Levels::of_others(hold.without_row()),
        waiter: Some(thread.to_owned()),
        letter: None,
        cap: None,
    };
    rounds::ask(hub, &ask)?;
    // Its task may have ended meanwhile (`super::task_over`): then nobody waits for the answer.
    if super::task_of(&hub.store, &cfg).is_none_or(|now| now.id != task.id) {
        rounds::task_over(hub, thread);
        return Err(Refused::error("ended", "your task ended: nothing was asked".to_owned()));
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

/// Whether this computer's own row holds the bot's turn on what `thread` asks. Not an outside app's thread, which that
/// app's own rules hold ([`level`]).
pub fn is_under_own_row(hub: &Hub, thread: &str) -> bool {
    let cfg = hub.store.bot(thread).ok().flatten().map(|row| row.config);
    cfg.and_then(|cfg| external::of_thread(&hub.store, &cfg)).is_none()
}

/// Why [`told`] tells a thread nothing: the question isn't the one it waits for any more.
const REPLACED: &str = "replaced";

/// Said where no answer comes.
const UNHEARD: &str = "Your chat's turn on your question was stopped, failed or ended without an answer, so no answer \
                       comes. Go on without it.";

/// What became of `question`, which a thread asked `bot` for its task `task`, reaches it as words from its chat, at its
/// next step: the answer, at the level of the turn that gave it, or, unless it asked again since, that none comes.
pub fn told(hub: &Hub, bot: &str, task: &str, question: &Question) {
    let Some(hub) = hub.me() else { return };
    let answer = question.answer.as_deref().filter(|_| question.state == State::Answered);
    let hold = if answer.is_some() { Hold::message(question.level()) } else { Hold::FREE };
    let words = Words {
        text: answer.unwrap_or(UNHEARD),
        passed: Passed::Told,
        ended: Ended::Refuse,
        hold,
        // Its capsule opens at the question. None for the host's own words, which are in no conversation.
        answers: answer.map(|_| question),
    };
    // Under the box's lock, as the words go: it may have asked again meanwhile.
    let mut newest = false;
    let close = || {
        newest = rounds::wait_over(&hub, &question.id)?;
        if newest || answer.is_some() {
            Ok(())
        } else {
            Err(Refused::error(REPLACED, "it waits for another".to_owned()))
        }
    };
    if let Err(error) = tell::tell_closing(&hub, bot, task, &words, close) {
        if analytics::category(&error) != REPLACED {
            tracing::warn!(task, error = format!("{error:#}"), "couldn't tell a thread what its chat answered");
        }
        return;
    }
    if newest {
        let closed = if answer.is_some() { Closed::Answered } else { Closed::Unanswered };
        counted(&hub, Event::ChatAnswered, closed);
    }
    if answer.is_some() {
        hub.work.carry(&question.asker, question.hops);
        let by = tasks::load(&hub.store, bot).into_iter().find(|t| t.id == task).and_then(|t| t.started_by);
        msg_level::record_cross_domain(&hub, None, by.as_ref(), "answer", Level::of(question.level()), "sent");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockExt;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::chat::rounds::End;
    use crate::chat::team::control::clients;
    use crate::store::rounds::Reason;
    use crate::store::{Lane, Limit, LimitKey};
    use codync_network::Access;

    /// `b1`, its threads and their tasks. No fork takes its turn: only what a question leaves behind is under test.
    fn boxed(hub: &Hub) {
        hub.rounds.hold();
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
        put(&hub, "thread-1", &json!({"question": "which?"})).expect("asked");
        assert!(rounds::waits(&hub, "thread-1"), "its task waits for the answer");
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

    /// The questions `thread` asked, oldest first.
    fn asked(hub: &Hub, thread: &str) -> Vec<Question> {
        let mut open = hub.store.open_questions().expect("read");
        open.retain(|q| q.asker == thread);
        open
    }

    fn ends(hub: &Hub, question: &Question, end: &End) {
        assert!(rounds::end(hub, &question.id, end), "it was open");
    }

    fn answer(text: &str) -> End {
        End::Answered { text: text.into(), held: Levels::default(), shown: false }
    }

    fn told_by(hub: &Hub, task: &str) -> Vec<String> {
        use super::super::later::{self, By};
        let task = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == task).expect("the task");
        later::by(&task, &By::Talk)
    }

    #[tokio::test]
    async fn a_question_is_a_message_of_the_conversation_at_the_level_it_carries() {
        let hub = hub();
        boxed(&hub);
        put(&hub, "thread-1", &json!({"question": "Which folder?"})).expect("asked");
        let page = conversation::handed(&hub, "b1", "thread-1", "i1").expect("opened");
        let said = || {
            let said = hub.store.messages_after(&Lane::main(&page.id), 0, 10).expect("read");
            said.last().expect("the question").data.clone()
        };
        let first = said();
        assert_eq!((&first["text"], &first["author"]), (&json!("Which folder?"), &json!("thread-1")));
        assert_eq!(first.get(msg_level::FIELD), None, "held by nothing");
        assert!(first["request"].is_null(), "it reads as the thread's words");
        // No client lists a thread among the bots: the message says whose it is.
        let from = &first[super::super::peer::FROM];
        assert_eq!((&from["taskId"], &from["title"], &from["botId"]), (&json!("i1"), &json!("Docs"), &json!("b1")));
        // The user's thread, handling an app's message, asks at that message's level.
        hub.ceilings.hold("thread-1", Hold::message(Access::Ask));
        put(&hub, "thread-1", &json!({"question": "And which file?"})).expect("asked");
        assert_eq!(said()[msg_level::FIELD], "ask");
    }

    #[tokio::test]
    async fn a_question_nobody_could_answer_closes_and_its_thread_hears_so() {
        let hub = hub();
        boxed(&hub);
        for question in ["Which one?", "And this?"] {
            put(&hub, "thread-x", &json!({"question": question})).expect("asked");
        }
        let [earlier, newest] = asked(&hub, "thread-x").try_into().expect("two");
        let row = |home: &str| {
            let of = crate::store::rounds::records::of_round(&newest.page, newest.round);
            let record = hub.store.record(home, &of).expect("read").expect("one a round, however much is asked");
            hub.store.entry(&record.capsule.expect("a capsule")).expect("a row").data["conversation"].clone()
        };
        let chat = row("b1");
        assert_eq!((&chat["name"], &chat["state"]), (&json!("From X"), &json!("waiting")));
        assert_eq!(chat["app"]["label"], "App X");
        ends(&hub, &earlier, &End::Passed);
        assert!(rounds::waits(&hub, "thread-x"), "an earlier question's end leaves this one open");
        assert!(hub.store.history("thread-x", i64::MAX, 5).expect("read").iter().all(|e| e.data["from"] != "host"));
        ends(&hub, &newest, &End::failed(Reason::Error, "it broke"));
        assert!(!rounds::waits(&hub, "thread-x"));
        assert_eq!((&row("thread-x")["state"], &row("b1")["state"]), (&json!("failed"), &json!("failed")));
        let told = hub.store.history("thread-x", i64::MAX, 5).expect("read");
        assert!(told.iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("no answer comes"))));
    }

    /// The answer of its bot's fork goes to the thread as words and closes its wait; an earlier question's late answer
    /// reaches it all the same, and leaves the newest one open.
    #[tokio::test]
    async fn an_answer_reaches_its_thread_and_closes_only_its_own_question() {
        let hub = hub();
        boxed(&hub);
        for question in ["Which one?", "Or prod?"] {
            put(&hub, "thread-1", &json!({"question": question})).expect("asked");
        }
        let [earlier, newest] = asked(&hub, "thread-1").try_into().expect("two");
        ends(&hub, &earlier, &answer("The staging one."));
        assert!(rounds::waits(&hub, "thread-1"), "the newest question still waits");
        ends(&hub, &newest, &answer("Prod after all."));
        assert!(!rounds::waits(&hub, "thread-1"), "answered");
        assert_eq!(told_by(&hub, "i1"), ["The staging one.", "Prod after all."], "both passed on as words");
    }

    /// A thread's question to its chat is one more round of its chain, as any message is: the answer brings the thread
    /// that far, and the bot's limit on rounds refuses the one past it.
    #[tokio::test]
    async fn a_threads_questions_count_towards_the_limit_on_rounds() {
        let hub = hub();
        boxed(&hub);
        let mut owner = hub.store.bot("b1").expect("read").expect("b1").config;
        owner.limits.set(LimitKey::ConversationRounds, Limit { on: true, at: 4 });
        hub.store.save_bot(&owner).expect("saved");
        hub.team.start_turn("thread-1", 2);
        let ask = || put(&hub, "thread-1", &json!({"question": "Which one?"}));
        for round in [3, 4] {
            ask().expect("within the limit");
            ends(&hub, &asked(&hub, "thread-1").remove(0), &answer("Staging."));
            assert_eq!(limit::hops(&hub, "thread-1"), round);
        }
        let refused = ask().expect_err("past it");
        assert_eq!(refused.downcast_ref::<Refused>().map(|refused| refused.category), Some("rounds"));
    }

    /// A thread whose turn ends as its answer comes finds the wait or the answer, never neither: it would report
    /// without it. `work::finished` looks under the box's lock, so the wait ends under it, as the answer is posted.
    #[tokio::test]
    async fn the_wait_lasts_until_the_answer_is_posted() {
        let hub = hub();
        boxed(&hub);
        put(&hub, "thread-1", &json!({"question": "Which one?"})).expect("asked");
        let question = asked(&hub, "thread-1").remove(0);
        let boxes = hub.work.boxes.locked();
        let (answering, runtime) = (hub.clone(), tokio::runtime::Handle::current());
        let answers = std::thread::spawn(move || {
            let _runtime = runtime.enter();
            rounds::end(&answering, &question.id, &answer("The staging one."))
        });
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(rounds::waits(&hub, "thread-1"), "no answer is posted yet");
        }
        drop(boxes);
        assert!(answers.join().expect("answered"));
        assert!(!rounds::waits(&hub, "thread-1"));
        assert_eq!(told_by(&hub, "i1"), ["The staging one."]);
    }

    #[tokio::test]
    async fn an_open_question_goes_with_its_task() {
        let hub = hub();
        boxed(&hub);
        put(&hub, "thread-1", &json!({"question": "Which one?"})).expect("asked");
        assert!(rounds::task_over(&hub, "thread-1"), "it went unanswered");
        assert!(!rounds::waits(&hub, "thread-1"));
        assert!(asked(&hub, "thread-1").is_empty());
        assert!(!rounds::task_over(&hub, "thread-1"), "said once");
    }
}
