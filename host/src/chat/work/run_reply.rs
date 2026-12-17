//! A routine's run asks another bot (`message_bot`, which a run calls as its bot: `tools::acting_as`): the answer
//! comes back to the run's own thread, never to the bot's chat. While a request it sent is open its task waits for the
//! answer as for `ask_chat` (`ask_chat::waits`), so its result isn't posted before it; the routine's time limit still
//! counts, from the run's start (`sources::watch`). The answer reaches it as a message at its next step, or as a turn
//! of its own. One that comes once the run has ended (past its time limit, cut off by a restart) reopens it as a
//! message does (`tell`'s `Ended::Reopen`), and what it comes to then is reported to the chat (`sources::run_over`).
//! A run that was stopped can't take it: the answer goes to the bot's chat, as before, so the sender always hears.

use super::tasks;
use super::tell::{self, Ended, Passed, Words};
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::chat::prompt::Asked;
use crate::hub::Hub;
use crate::prompt::{Element, Tag};
use serde::Serialize;
use serde_json::json;
use std::sync::Arc;

/// Said with another bot's answer in the run's thread.
const REPLIED: &str = "This is another bot's answer to the request you sent with message_bot during this run, not \
    the user's words. Go on with your run with it; your last message is again the run's result.";

/// Where an answer went: `run_replied`'s `outcome`.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Went {
    /// To the run while it works, at its next step or as its next turn.
    Run,
    /// It had ended: the answer reopened it.
    Reopened,
    /// It couldn't take it (stopped, or gone): the answer went to the bot's chat.
    Chat,
}

/// The routine run whose thread `turn` is: its task's id. None for a bot's chat, a group chat or any other thread.
pub fn asking(hub: &Hub, turn: &str) -> Option<String> {
    let cfg = hub.store.bot(turn).ok()??.config;
    if !cfg.is_thread() || cfg.is_group_chat() {
        return None;
    }
    let task = super::task_of(&hub.store, &cfg)?;
    task.source.is_routine().then_some(task.id)
}

/// `thread` sent `request`, which it waits for the answer to. Called before the request can be answered, so an answer
/// that comes at once still finds it.
pub fn sent(hub: &Hub, thread: &str, request: &str) {
    hub.work.run_asks.locked().entry(thread.to_owned()).or_default().insert(request.to_owned());
}

/// At host start: the run `task` of `bot` still waits for `request`, which the last process left open.
pub fn rewait(hub: &Hub, bot: &str, task: &str, request: &str) {
    let run = tasks::load(&hub.store, bot).into_iter().find(|t| t.id == task && t.status == tasks::Status::Working);
    if let Some(thread) = run.and_then(|t| t.thread) {
        sent(hub, &thread, request);
    }
}

/// Whether `thread` waits for an answer to a request it sent.
pub(crate) fn waits(hub: &Hub, thread: &str) -> bool {
    hub.work.run_asks.locked().contains_key(thread)
}

/// `thread`'s task ended: it waits for nothing now, and an answer that comes later reopens it.
pub(super) fn forget(hub: &Hub, thread: &str) {
    hub.work.run_asks.locked().remove(thread);
}

/// `thread` waits no more for `request`: it was answered, or never went out. One it never waited for (a session's)
/// leaves the others waiting.
pub fn closed(hub: &Hub, thread: &str, request: &str) {
    let mut open = hub.work.run_asks.locked();
    if let Some(requests) = open.get_mut(thread) {
        requests.remove(request);
        if requests.is_empty() {
            open.remove(thread);
        }
    }
}

/// Hands `text`, another bot's answer to `request` `hops` into its chain, to the run `task` of `bot`; `held` when a
/// network rule holds the answer to a ceiling, so `text` only says it went to the chat. False when the run can't take
/// it (stopped, or gone): the caller sends it to the bot's chat instead.
pub fn answer(hub: &Arc<Hub>, bot: &str, task: &str, request: &str, text: &str, hops: u8, held: bool) -> bool {
    let thread = tasks::load(&hub.store, bot).into_iter().find(|t| t.id == task).and_then(|t| t.thread);
    let words =
        Words { text, now: true, passed: Passed::Replied, ended: Ended::Reopen, level: codync_network::Access::Allow };
    let close = || {
        if let Some(thread) = &thread {
            closed(hub, thread, request);
        }
    };
    let went = match tell::tell_closing(hub, bot, task, &words, close) {
        Ok(told) => {
            // A request it sends next is one more round of the chain (`limit::hops`).
            if let Some(thread) = &thread {
                hub.work.chain.locked().entry(thread.clone()).and_modify(|at| *at = (*at).max(hops)).or_insert(hops);
            }
            if matches!(told, tell::Told::Reopened { .. }) { Went::Reopened } else { Went::Run }
        }
        Err(error) => {
            tracing::info!(task, error = format!("{error:#}"), "a run couldn't take its answer: it goes to the chat");
            Went::Chat
        }
    };
    let properties = json!({"outcome": went, "held": held});
    analytics::capture(hub, Event::RunReplied, properties.as_object().cloned().unwrap_or_default());
    went != Went::Chat
}

/// Another bot's answer (`text`, its `<bot_reply>` words) as the run's thread hears it.
pub fn framed(text: &Asked) -> String {
    text.within(Element::new(Tag::BotReply)).ours(REPLIED).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::chat::work::phase::{self, Await, Phase};
    use crate::store::BotConfig;
    use serde_json::Value;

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

    fn posted(hub: &Hub, thread: &str) -> Vec<Value> {
        let entries = hub.store.history(thread, i64::MAX, 20).expect("read");
        entries.into_iter().map(|e| e.data).filter(|d| Passed::of(d) == Some(Passed::Replied)).collect()
    }

    #[test]
    fn only_a_routines_run_asks_for_its_thread() {
        let hub = boxed("working");
        assert_eq!(asking(&hub, "thread-r").as_deref(), Some("r"));
        assert_eq!(asking(&hub, "thread-1"), None, "the bot's own task: its chat asks");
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
        let fine = "Rev replied to your message_bot request q1 (\"look\"):\n\nfine";
        assert!(answer(&hub, "b1", "r", "q1", fine, 3, false));
        assert!(waits(&hub, "thread-r"), "one more answer to come");
        assert_eq!(posted(&hub, "thread-r")[0]["text"], fine);
        assert_eq!(hub.work.hops("thread-r"), 3, "a request it sends next is one more round");
        let gone = "Ana couldn't finish your message_bot request q2 (\"x\"): gone";
        assert!(answer(&hub, "b1", "r", "q2", gone, 1, false));
        assert!(!waits(&hub, "thread-r"));
        assert_eq!(hub.work.hops("thread-r"), 3, "the chain's count never goes back");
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
            answer(&answering, "b1", "r", "q1", "Rev replied", 1, false)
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
        assert!(answer(&hub, "b1", "r", "q1", "Rev replied", 1, false));
        let run = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == "r").expect("the run");
        assert_eq!((run.status, run.restarted), (tasks::Status::Working, true), "it goes on in its session");
        assert_eq!(posted(&hub, "thread-r").len(), 1);

        let hub = boxed("stopped");
        assert!(!answer(&hub, "b1", "r", "q1", "Rev replied", 1, false), "the chat takes it");
        assert_eq!(posted(&hub, "thread-r").len(), 0);
    }

    #[tokio::test]
    async fn an_answer_it_never_waited_for_leaves_the_others_waiting() {
        let hub = boxed("working");
        sent(&hub, "thread-r", "bot");
        assert!(answer(&hub, "b1", "r", "session", "A session replied", 1, false));
        assert!(waits(&hub, "thread-r"), "the bot's answer is still to come");
        assert!(answer(&hub, "b1", "r", "bot", "Rev replied", 1, false));
        assert!(!waits(&hub, "thread-r"));
    }

    #[test]
    fn a_working_run_waits_again_after_a_restart_and_an_ended_one_doesnt() {
        let hub = boxed("working");
        rewait(&hub, "b1", "r", "q1");
        assert!(waits(&hub, "thread-r"));
        let hub = boxed("failed");
        rewait(&hub, "b1", "r", "q1");
        assert!(!waits(&hub, "thread-r"), "its answer reopens it");
    }

    #[test]
    fn the_run_hears_the_answer_as_another_bots_not_the_users() {
        let heard = framed(&Asked::said("Rev replied to your message_bot request q1:\n\nfine"));
        let open = format!("<{}>", Tag::BotReply.name());
        assert!(heard.starts_with(&open) && heard.contains("not the user's words"), "{heard}");
    }
}
