//! A thread asks another bot (`send_message`, which a thread calls as its bot: `tools::acting_as`): the answer comes
//! back to that thread, never to the bot's chat. While a request it sent is open its task waits for the answer as for
//! `ask_chat` (`ask_chat::waits`), so its result isn't posted before it; a routine's time limit still counts, from the
//! run's start (`sources::watch`). The answer reaches it as a message at its next step, or as a turn of its own, held to
//! the level it came with. One that comes once its task has ended (past a run's time limit, cut off by a restart)
//! reopens it as a message does (`tell`'s `Ended::Reopen`). When the thread can't take it (stopped, or gone), the bot's
//! chat does for work of the bot's own and its routines; a thread the user or an app started is theirs, so the answer
//! stays in the two bots' conversation.

use super::tasks::{self, Task};
use super::tell::{self, Ended, Passed, Words};
use crate::LockExt;
use crate::access::Level;
use crate::analytics::{self, Event};
use crate::chat::prompt::Asked;
use crate::chat::team::Hold;
use crate::hub::Hub;
use crate::prompt::{Element, Tag};
use crate::store::{BotConfig, Store};
use anyhow::anyhow;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// Said with another bot's or thread's answer in the thread.
const REPLIED: &str = "This is the answer to a message you sent from here (send_message to a bot or \
    another thread), not the user's words. Go on with your work with it; your last message is again what it came to.";

/// Told to a thread whose agent can't work as carefully as another bot's answer needs.
const CANT_HOLD: &str = "An answer to the request you sent with send_message came, but your agent has no mode careful \
    enough to read it here. Go on without it, and say in your last message that you couldn't read it.";

/// The thread a request was asked from, as the request's message keeps it (`data.fromThread`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Asker {
    pub task_id: String,
    pub title: String,
    /// The bot whose thread it is.
    pub bot_id: String,
    /// The outside app that started it, as `peer` names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<Value>,
    /// Its bot's chat takes an answer the thread can't: work of the bot's own, or a routine's run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_chat: bool,
}

impl Asker {
    /// Who asks, as the bot asked reads it. `name`: the thread's bot, or the app.
    pub fn who(asker: Option<&Self>, name: &str) -> String {
        match asker {
            None => format!("Another Codync bot, {name},"),
            Some(Self { title, app: None, .. }) => format!("Another Codync bot, {name}, in its thread \"{title}\","),
            Some(Self { title, .. }) => {
                format!("{name}, an outside app the user connected, in a thread it started, \"{title}\",")
            }
        }
    }
}

/// Where an answer went: `run_replied`'s `outcome`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Went {
    /// To the thread while it works, at its next step or as its next turn.
    #[serde(rename = "run")]
    Thread,
    /// Its task had ended: the answer reopened it.
    Reopened,
    /// It couldn't take it: the answer went to the bot's chat.
    Chat,
    /// It couldn't take it, and it isn't the chat's: the answer stays in the conversation.
    Nowhere,
}

/// Whether thread `cfg` may ask other bots: any that works for its bot, the user or an app. A plan thread only plans,
/// and a thread without a bot has none to ask as.
pub fn may_ask(cfg: &BotConfig) -> bool {
    cfg.is_thread() && !cfg.is_group_chat() && !cfg.plan && !cfg.plain
}

/// The thread `turn` is, to ask another bot from. None for a bot's chat or a group chat.
pub fn asking(hub: &Hub, turn: &str) -> Option<Asker> {
    let cfg = hub.store.bot(turn).ok()??.config;
    may_ask(&cfg).then(|| named(hub, &cfg)).flatten()
}

/// Names the thread `author` on the message `data` it wrote in a conversation (`data.fromThread`): no client lists a
/// thread among the bots. Its report comes once its task ended, and is named the same. Nothing for a bot.
pub fn sign(hub: &Hub, author: &str, data: &mut Value) {
    let Some(cfg) = author_thread(&hub.store, author) else { return };
    match named(hub, &cfg).or_else(|| last_named(&hub.store, &cfg)) {
        Some(thread) => data[super::peer::FROM] = serde_json::json!(thread),
        None => analytics::capture(hub, Event::ThreadMessageUnnamed, serde_json::Map::new()),
    }
}

/// [`sign`] for a message saved without its thread's name, as the clients read it: `data` of one by `author`.
pub fn sign_saved(store: &Store, author: &str, data: &mut Value) {
    let named = author_thread(store, author).and_then(|cfg| last_named(store, &cfg));
    if let Some(thread) = named {
        data[super::peer::FROM] = serde_json::json!(thread);
    }
}

/// The thread `author` is, parked with its archived tasks or not. None for a bot, and for a thread that was removed.
fn author_thread(store: &Store, author: &str) -> Option<BotConfig> {
    let row = store.bot(author).ok().flatten();
    let cfg = match row {
        Some(row) => (!row.deleted).then_some(row.config),
        None => store.parked_thread(author).ok().flatten(),
    }?;
    (cfg.is_thread() && !cfg.is_group_chat()).then_some(cfg)
}

/// The thread `cfg` as a message names it whatever became of its task: working, ended or archived.
fn last_named(store: &Store, cfg: &BotConfig) -> Option<Asker> {
    let tasks = tasks::load(store, cfg.owner());
    let task = tasks::display_task(&tasks, &cfg.id).cloned();
    let task = task.or_else(|| super::archive::last_of(store, cfg.owner(), &cfg.id))?;
    Some(on_task(cfg, task, false))
}

/// The thread `cfg` as a message names it.
fn named(hub: &Hub, cfg: &BotConfig) -> Option<Asker> {
    let task = super::task_of(&hub.store, cfg)?;
    let to_chat = !task.source.is_user() && !super::direct(hub, cfg);
    Some(on_task(cfg, task, to_chat))
}

/// The thread `cfg` with its `task`.
fn on_task(cfg: &BotConfig, task: Task, to_chat: bool) -> Asker {
    Asker {
        to_chat,
        app: task.started_by.as_ref().map(super::peer::app),
        task_id: task.id,
        title: task.title,
        bot_id: cfg.owner().to_owned(),
    }
}

/// Routine run `task_id` of `bot_id` as the thread that asked: what a request a host before 2.64.3 left open names
/// (`request.run`). A run's answer goes to its bot's chat when the run can't take it.
pub fn of_run(hub: &Hub, bot_id: &str, task_id: &str) -> Asker {
    let title = tasks::load(&hub.store, bot_id).into_iter().find(|t| t.id == task_id).map(|t| t.title);
    Asker {
        task_id: task_id.to_owned(),
        title: title.unwrap_or_default(),
        bot_id: bot_id.to_owned(),
        app: None,
        to_chat: true,
    }
}

/// `thread` sent `request`, which it waits for the answer to. Called before the request can be answered, so an answer
/// that comes at once still finds it.
pub fn sent(hub: &Hub, thread: &str, request: &str) {
    hub.work.bot_asks.locked().entry(thread.to_owned()).or_default().insert(request.to_owned());
}

/// At host start: `asker`'s thread, when it still works, waits for `request`, which the last process left open.
pub fn rewait(hub: &Hub, asker: &Asker, request: &str) {
    let tasks = tasks::load(&hub.store, &asker.bot_id);
    let task = tasks.into_iter().find(|t| t.id == asker.task_id && t.status == tasks::Status::Working);
    if let Some(thread) = task.and_then(|t| t.thread) {
        sent(hub, &thread, request);
    }
}

/// Whether `thread` waits for an answer to a request it sent.
pub(crate) fn waits(hub: &Hub, thread: &str) -> bool {
    hub.work.bot_asks.locked().contains_key(thread)
}

/// `thread`'s task ended: it waits for nothing now, and an answer that comes later reopens it.
pub(super) fn forget(hub: &Hub, thread: &str) {
    hub.work.bot_asks.locked().remove(thread);
}

/// `thread` waits no more for `request`: it was answered, or never went out. One it never waited for (a session's)
/// leaves the others waiting.
pub fn closed(hub: &Hub, thread: &str, request: &str) {
    let mut open = hub.work.bot_asks.locked();
    if let Some(requests) = open.get_mut(thread) {
        requests.remove(request);
        if requests.is_empty() {
            open.remove(thread);
        }
    }
}

/// Another bot's answer on its way to the thread that asked.
pub struct Answer<'a> {
    /// The request it answers, and that request's message in the conversation the answer is in too: none for the host's
    /// own words, which aren't.
    pub request: &'a str,
    pub message: Option<&'a str>,
    pub text: &'a str,
    /// How far into its chain it is.
    pub hops: u8,
    /// What holds the thread's turn on it.
    pub hold: Hold,
    /// One of this computer's own bots gave it.
    pub here: bool,
}

/// Hands `answer` to `asker`'s thread. False when the thread can't take it and its bot's chat should.
pub fn answer(hub: &Arc<Hub>, asker: &Asker, answer: &Answer<'_>) -> bool {
    let Answer { request, message, text, hops, hold, here } = *answer;
    let (bot, id) = (asker.bot_id.as_str(), asker.task_id.as_str());
    let hold = hold.of_answer();
    let task = tasks::load(&hub.store, bot).into_iter().find(|t| t.id == id);
    let thread = task.as_ref().and_then(|t| t.thread.clone());
    let passed = Passed::Replied { here };
    let words = Words { text, now: true, passed, ended: Ended::Reopen, hold, answers: message };
    let close = || {
        if let Some(thread) = &thread {
            closed(hub, thread, request);
        }
        Ok(())
    };
    let by = task.as_ref().and_then(|t| t.started_by.as_ref());
    let record = |outcome| super::level::record_cross_domain(hub, None, by, "answer", Level::of(hold.carried), outcome);
    let cfg = thread.as_deref().and_then(|t| hub.store.bot(t).ok().flatten()).map(|row| row.config);
    let told = if cfg.is_some_and(|cfg| !hub.ceilings.can_hold(&hub.store, &cfg, hold.access())) {
        record("cant_hold");
        // It hears that the wait is over, never the words.
        let passed = Passed::Replied { here: false };
        let words = Words { text: CANT_HOLD, hold: Hold::FREE, passed, answers: None, ..words };
        if let Err(error) = tell::tell_closing(hub, bot, id, &words, close) {
            tracing::info!(task = id, error = format!("{error:#}"), "couldn't tell a thread its answer can't be read");
        }
        Err(anyhow!("its agent has no mode careful enough for the answer"))
    } else {
        tell::tell_closing(hub, bot, id, &words, close)
    };
    let went = match told {
        Ok(told) => {
            // A request it sends next is one more round of the chain (`limit::hops`).
            if let Some(thread) = &thread {
                hub.work.carry(thread, hops);
            }
            if matches!(told, tell::Told::Reopened { .. }) { Went::Reopened } else { Went::Thread }
        }
        Err(error) => {
            tracing::info!(task = id, error = format!("{error:#}"), "a thread couldn't take a bot's answer");
            if asker.to_chat { Went::Chat } else { Went::Nowhere }
        }
    };
    let source = task.as_ref().map(super::ask_chat::asker);
    let properties = json!({"outcome": went, "held": hold.access().is_ceiling(), "source": source});
    analytics::capture(hub, Event::RunReplied, properties.as_object().cloned().unwrap_or_default());
    if matches!(went, Went::Thread | Went::Reopened) {
        record("sent");
    }
    went != Went::Chat
}

/// Another bot's answer (`text`, its `<bot_reply>` words) as the thread hears it.
pub fn framed(text: &Asked) -> String {
    text.within(Element::new(Tag::BotReply)).ours(REPLIED).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::chat::work::phase::{self, Await, Phase};
    use crate::store::{EntryKind, Lane};
    use codync_network::Access;

    /// `b1`'s box: a routine's run at `status` on `thread-r`, and the bot's own task on `thread-1`.
    fn boxed(status: &str) -> Arc<Hub> {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        for id in ["thread-r", "thread-1"] {
            let thread = BotConfig { thread_of: Some("b1".into()), ..bot(id, "Mika", "/tmp") };
            hub.store.save_bot(&thread).expect("saved");
        }
        let tasks = json!([
            {"id": "r", "title": "Nightly", "brief": "x", "status": status, "order": 1, "createdAt": 0, "startedAt": 1,
                "thread": "thread-r", "source": {"kind": "routine", "id": "n", "run": "n1"}},
            {"id": "a", "title": "Docs", "brief": "x", "status": "working", "order": 2, "createdAt": 0, "startedAt": 1,
                "thread": "thread-1"},
        ]);
        hub.store.kv_set(&format!("{}b1", tasks::PREFIX), &tasks.to_string()).expect("saved");
        hub
    }

    fn asker(task: &str) -> Asker {
        let title = if task == "r" { "Nightly" } else { "Docs" };
        Asker { task_id: task.into(), title: title.into(), bot_id: "b1".into(), app: None, to_chat: true }
    }

    /// Answer `text` to `request`, free of any level, one round into its chain.
    fn reply<'a>(request: &'a str, text: &'a str) -> Answer<'a> {
        Answer { request, message: None, text, hops: 1, hold: Hold::FREE, here: true }
    }

    fn posted(hub: &Hub, thread: &str) -> Vec<Value> {
        let entries = hub.store.history(thread, i64::MAX, 20).expect("read");
        entries.into_iter().map(|e| e.data).filter(|d| matches!(Passed::of(d), Some(Passed::Replied { .. }))).collect()
    }

    #[test]
    fn only_a_routines_bot_asks_for_its_thread() {
        let hub = boxed("working");
        assert_eq!(asking(&hub, "thread-r").expect("a run").task_id, "r");
        assert_eq!(asking(&hub, "thread-1"), Some(asker("a")), "the bot's own task");
        assert_eq!(asking(&hub, "b1"), None, "the bot's chat");
    }

    #[tokio::test]
    async fn a_working_run_takes_its_answer_and_stops_waiting() {
        let hub = boxed("working");
        sent(&hub, "thread-r", "q1");
        sent(&hub, "thread-r", "q2");
        assert!(super::super::ask_chat::waits(&hub, "thread-r"), "its task waits for the answer");
        let run = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "r").expect("the run");
        assert_eq!(phase::of(&hub, &run), Some(Phase::Awaiting(Await::Bot)), "its row says so");
        assert!(phase::busy(&hub, "thread-r"));
        let fine = "Rev replied to your send_message request q1 (\"look\"):\n\nfine";
        assert!(answer(&hub, &asker("r"), &Answer { hops: 3, ..reply("q1", fine) }));
        assert!(waits(&hub, "thread-r"), "one more answer to come");
        assert_eq!(posted(&hub, "thread-r")[0]["text"], fine);
        assert_eq!(hub.work.hops("thread-r"), 3, "a request it sends next is one more round");
        let gone = "Ana couldn't finish your send_message request q2 (\"x\"): gone";
        assert!(answer(&hub, &asker("r"), &reply("q2", gone)));
        assert!(!waits(&hub, "thread-r"));
        assert_eq!(hub.work.hops("thread-r"), 3, "the chain's count never goes back");
    }

    /// The rounds count those without the user: their message starts the count over, what the host posts doesn't, and
    /// a task added in a chain is as far into it as the task was.
    #[tokio::test]
    async fn a_written_message_starts_a_threads_chain_over() {
        let hub = boxed("working");
        let thread = |id: &str| hub.store.bot(id).expect("read").expect("saved").config;
        let turn = |id: &str, data: &Value| {
            let entry = hub.add_entry(&Lane::main(id), EntryKind::User, 1, data).expect("saved");
            super::super::thread_turn_starts(&hub, &thread(id), &[entry.id]);
            hub.work.hops(id)
        };
        let host = json!({"text": "Rev replied", "from": "host", "botReply": true});
        assert!(answer(&hub, &asker("r"), &Answer { hops: 7, ..reply("q1", "Rev replied") }));
        assert_eq!(turn("thread-r", &host), 7, "the turn on the answer goes on in its chain");
        assert_eq!(turn("thread-r", &json!({"text": "go on"})), 0, "the user's message starts a new one");

        tasks::change(&hub, "b1", |tasks| {
            tasks::find(tasks, "a")?.hops = 4;
            Ok(())
        })
        .expect("saved");
        assert_eq!(turn("thread-1", &json!({"text": "Docs", "from": "host"})), 4, "its task came from a chain");
        assert_eq!(turn("thread-1", &json!({"text": "go on"})), 0);
        assert_eq!(turn("thread-1", &json!({"text": "Report.", "from": "host"})), 0, "the old count stays gone");
    }

    /// A run whose turn ends as its answer comes must find the wait or the answer, never neither: it would end with a
    /// result written without it. `work::finished` looks under the box's lock, so the wait lasts until the answer is
    /// posted under it.
    #[tokio::test]
    async fn the_wait_lasts_until_the_answer_is_posted() {
        let hub = boxed("working");
        sent(&hub, "thread-r", "q1");
        let boxes = hub.work.boxes.locked();
        let (answering, runtime) = (hub.clone(), tokio::runtime::Handle::current());
        let answered = std::thread::spawn(move || {
            let _runtime = runtime.enter();
            answer(&answering, &asker("r"), &reply("q1", "Rev replied"))
        });
        // It can't post while the box is locked: all that time the run still waits.
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(waits(&hub, "thread-r"), "no answer is posted yet");
        }
        assert_eq!(posted(&hub, "thread-r").len(), 0);
        drop(boxes);
        assert!(answered.join().expect("answered"));
        assert!(!waits(&hub, "thread-r"));
        assert_eq!(posted(&hub, "thread-r").len(), 1);
    }

    #[tokio::test]
    async fn an_ended_run_is_reopened_and_a_stopped_one_leaves_it_to_the_chat() {
        let hub = boxed("failed");
        assert!(answer(&hub, &asker("r"), &reply("q1", "Rev replied")));
        let run = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "r").expect("the run");
        assert_eq!((run.status, run.restarted), (tasks::Status::Working, true), "it goes on in its session");
        assert_eq!(posted(&hub, "thread-r").len(), 1);

        let hub = boxed("stopped");
        assert!(!answer(&hub, &asker("r"), &reply("q1", "Rev replied")), "the chat takes it");
        assert_eq!(posted(&hub, "thread-r").len(), 0);
        let users = Asker { to_chat: false, ..asker("r") };
        let kept = answer(&hub, &users, &reply("q1", "Rev replied"));
        assert!(kept, "the user's own thread: its bot's chat never hears of it");
    }

    #[tokio::test]
    async fn an_answer_it_never_waited_for_leaves_the_others_waiting() {
        let hub = boxed("working");
        sent(&hub, "thread-r", "bot");
        assert!(answer(&hub, &asker("r"), &reply("session", "A session replied")));
        assert!(waits(&hub, "thread-r"), "the bot's answer is still to come");
        assert!(answer(&hub, &asker("r"), &reply("bot", "Rev replied")));
        assert!(!waits(&hub, "thread-r"));
    }

    #[tokio::test]
    async fn a_thread_that_cant_read_the_answer_hears_so_and_stops_waiting() {
        let hub = boxed("working");
        let thread = hub.store.bot("thread-1").expect("read").expect("saved").config;
        hub.ceilings.note_modes(&thread, None);
        sent(&hub, "thread-1", "q1");
        let talk = crate::chat::team::conversation::handed(&hub, "b1", "thread-1", "a").expect("opened");
        let asked = hub.add_entry(&Lane::main(&talk.id), EntryKind::Agent, 1, &json!({"text": "look"})).expect("asked");
        let users = Asker { to_chat: false, ..asker("a") };
        let secret =
            Answer { message: Some(&asked.id), hold: Hold::message(Access::Ask), ..reply("q1", "Rev replied: secret") };
        assert!(answer(&hub, &users, &secret));
        assert!(!waits(&hub, "thread-1"));
        assert_eq!(posted(&hub, "thread-1")[0].get("conversation"), None, "a capsule would say it read the answer");
        let heard = hub.store.history("thread-1", i64::MAX, 5).expect("read");
        let texts: Vec<&str> = heard.iter().filter_map(|e| e.data["text"].as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("no mode careful enough")), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains("secret")), "{texts:?}");
        let docs = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "a").expect("the task");
        assert!(docs.relayed.is_empty(), "the host's line is no word of its chat's: {:?}", docs.relayed);
    }

    /// A conversation can be deleted while its answer is on the way: the thread still gets the words, and the event says
    /// whose they were.
    #[tokio::test]
    async fn an_answer_whose_conversation_is_gone_keeps_its_words_and_is_reported() {
        let hub = boxed("working");
        let talk = crate::chat::team::conversation::handed(&hub, "b1", "thread-r", "r").expect("opened");
        let asked = hub.add_entry(&Lane::main(&talk.id), EntryKind::Agent, 1, &json!({"text": "look"})).expect("asked");
        let to_asked = |text| Answer { message: Some(&asked.id), ..reply("q1", text) };
        assert!(answer(&hub, &asker("r"), &to_asked("Rev replied: linked")));
        assert!(answer(&hub, &asker("r"), &reply("q2", "Rev replied: in no conversation")));
        hub.delete_bot(&talk.id).expect("deleted");
        assert!(answer(&hub, &asker("r"), &to_asked("Rev replied: gone")));
        assert!(answer(&hub, &asker("r"), &Answer { here: false, ..to_asked("Rev replied: gone too") }));
        // Its bot's own answer starts their conversation again, for a task its chat handed out.
        let chats = |task: &str| {
            let (passed, ended, answers) = (Passed::Told, Ended::Refuse, Some(asked.id.as_str()));
            let words = Words { text: "From the chat", now: false, passed, ended, hold: Hold::FREE, answers };
            tell::tell_closing(&hub, "b1", task, &words, || Ok(())).expect("told");
        };
        chats("r");
        chats("a");

        let leads = |thread: &str, text: &str| {
            let heard = hub.store.history(thread, i64::MAX, 20).expect("read");
            let entry = heard.into_iter().find(|e| e.data["text"] == text).expect("heard");
            entry.data.get("conversation").is_some()
        };
        assert!(leads("thread-r", "Rev replied: linked") && leads("thread-1", "From the chat"));
        for text in ["Rev replied: in no conversation", "Rev replied: gone", "Rev replied: gone too", "From the chat"] {
            assert!(!leads("thread-r", text), "{text}");
        }
        let events = hub.analytics.take_events();
        let unlinked = events.iter().filter(|e| e["event"] == "answer_unlinked");
        let whose: Vec<&Value> = unlinked.map(|e| &e["properties"]["from"]).collect();
        assert_eq!(whose, ["here", "elsewhere", "chat"], "only those whose conversation is gone");
    }

    /// A task set aside has no thread, and keeps words without their level: one held goes to the chat, held there.
    #[tokio::test]
    async fn a_held_answer_to_a_task_set_aside_goes_to_the_chat() {
        let hub = boxed("working");
        tasks::change(&hub, "b1", |tasks| {
            tasks::find(tasks, "a")?.set_aside(0);
            Ok(())
        })
        .expect("saved");
        let relayed = || tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "a").expect("the task").relayed;
        assert!(
            !answer(
                &hub,
                &asker("a"),
                &Answer { hold: Hold::message(Access::Ask), ..reply("q1", "Rev replied: held") }
            ),
            "the chat takes it"
        );
        assert_eq!(relayed(), Vec::<String>::new());
        assert!(answer(&hub, &asker("a"), &reply("q2", "Rev replied: free")));
        assert_eq!(relayed(), ["Rev replied: free"], "it reads it when it starts again");
    }

    /// The same for what a working task keeps for a new session.
    #[tokio::test]
    async fn held_words_passed_on_to_a_working_task_arent_kept_with_it() {
        let hub = boxed("working");
        let words = Words {
            text: "held",
            now: false,
            passed: Passed::Told,
            ended: Ended::Refuse,
            hold: Hold::message(Access::Ask),
            answers: None,
        };
        tell::tell_closing(&hub, "b1", "a", &words, || Ok(())).expect("told");
        let docs = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "a").expect("the task");
        assert!(docs.relayed.is_empty(), "{:?}", docs.relayed);
        let posted = hub.store.history("thread-1", i64::MAX, 5).expect("read");
        assert_eq!(Passed::kept(posted.iter().map(|e| &e.data)), 0, "and it counts none as kept");
    }

    #[test]
    fn a_working_run_waits_again_after_a_restart_and_an_ended_one_doesnt() {
        let hub = boxed("working");
        rewait(&hub, &asker("r"), "q1");
        assert!(waits(&hub, "thread-r"));
        let hub = boxed("failed");
        rewait(&hub, &asker("r"), "q1");
        assert!(!waits(&hub, "thread-r"), "its answer reopens it");
    }

    #[test]
    fn the_run_hears_the_answer_as_another_bots_not_the_users() {
        let heard = framed(&Asked::said("Rev replied to your send_message request q1:\n\nfine"));
        let open = format!("<{}>", Tag::BotReply.name());
        assert!(heard.starts_with(&open) && heard.contains("not the user's words"), "{heard}");
    }
}
