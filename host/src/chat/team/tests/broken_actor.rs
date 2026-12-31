//! A bot whose actor breaks goes on with the next one, and whoever waits for its turn hears how it ended
//! (`agent::bot::revive`).

use super::*;
use crate::agent::bot::{Cmd, RecallAsk};
use crate::chat::work;
use std::cell::RefCell;
use std::pin::Pin;
use std::task::{Context, Wake, Waker};

/// What the agent is told of a turn that goes on.
const RESUMED: &str = "You've been resumed with your full conversation intact";

impl Fixture {
    /// Breaks `bot`'s actor: whom it answers panics as the answer comes.
    async fn breaks(&self, bot: &str) {
        struct Panics;
        impl Wake for Panics {
            fn wake(self: Arc<Self>) {
                panic!("this test breaks the actor");
            }
        }
        let (reply, mut answer) = tokio::sync::oneshot::channel();
        let waker = Waker::from(Arc::new(Panics));
        assert!(Pin::new(&mut answer).poll(&mut Context::from_waker(&waker)).is_pending());
        let question = Cmd::Recall { entry_id: "none".into(), ask: RecallAsk::default(), reply };
        self.hub.send_cmd(bot, question).unwrap();
        let answer = RefCell::new(answer);
        self.until(|| answer.borrow_mut().try_recv().is_ok()).await;
    }

    /// The turn that `bot`'s agent goes on with after a break runs until the test ends it.
    fn holds_on(&self, bot: &str) {
        self.script(bot, &json!([{"when": RESUMED, "hold": true}]));
    }

    /// `bot` gives a thread of its own a task, whose turn runs until the test ends it: the thread.
    async fn gives_a_task(&self, bot: &str) -> String {
        // `add_task` is for a turn of the bot's own chat, and that turn's end starts the task.
        self.hub.set_runtime(bot, |r| r.lane = Some(Lane::main(bot)));
        let task = json!({"title": "Build", "brief": "BLOCK the build"});
        work::call(&self.hub, bot, "add_task", &task).await.unwrap();
        self.hub.set_runtime(bot, |r| r.lane = None);
        work::dispatch(&self.hub, bot);
        self.until(|| self.prompts_of(bot).len() == 1).await;
        self.task(bot)["thread"].as_str().unwrap().to_owned()
    }

    /// The only task of `bot`, as the apps get it.
    fn task(&self, bot: &str) -> Value {
        work::wire(&self.hub, &self.hub.store.bot(bot).unwrap().unwrap().config)[0].clone()
    }

    /// What Codync says in `bot`'s chat.
    fn notices(&self, bot: &str) -> Vec<String> {
        let history = self.hub.store.history(bot, i64::MAX, 200).unwrap().into_iter();
        history.filter(|e| e.kind == "notice").map(|e| e.data["text"].as_str().unwrap().to_owned()).collect()
    }

    /// How `bot`'s agent processes opened its session, in order.
    fn sessions(&self, bot: &str) -> Vec<String> {
        let opened = std::fs::read_to_string(self.dir.join(bot).join("sessions.jsonl")).unwrap();
        let method = |line: &str| serde_json::from_str::<Value>(line).unwrap()["method"].as_str().unwrap().to_owned();
        opened.lines().map(method).collect()
    }
}

#[tokio::test]
async fn a_bot_whose_actor_broke_at_rest_answers_the_next_message() {
    let f = Fixture::new();
    f.breaks("b").await;
    f.send_user("thanks").await;
    f.until(|| f.finals("b") == ["reply: thanks"] && f.idle("b")).await;
    assert!(f.notices("b").is_empty(), "nothing of the user's was lost");
    f.shutdown().await;
}

#[tokio::test]
async fn a_turn_goes_on_in_its_session_after_its_actor_broke() {
    let f = Fixture::new();
    f.send_user("BLOCK the build").await;
    f.until(|| f.prompts().len() == 1).await;
    f.breaks("b").await;
    f.send_user("and the docs").await;
    f.until(|| f.finals("b").len() == 2 && f.idle("b")).await;
    let prompts = f.prompts();
    assert_eq!(prompts.len(), 3, "each once: {prompts:?}");
    assert!(prompts[1].contains(RESUMED), "{}", prompts[1]);
    assert!(prompts[2].contains("and the docs"), "{}", prompts[2]);
    assert_eq!(f.sessions("b"), ["session/new", "session/load"]);
    assert!(f.notices("b").is_empty(), "it goes on, so there is nothing to say");
    f.shutdown().await;
}

#[tokio::test]
async fn a_turn_that_breaks_twice_fails_and_the_next_message_is_answered() {
    let f = Fixture::new();
    f.holds_on("b");
    f.send_user("BLOCK the build").await;
    for prompts in 1..=2 {
        f.until(|| f.prompts().len() == prompts).await;
        f.breaks("b").await;
    }
    f.until(|| f.status("b") == BotStatus::Failed).await;
    assert_eq!(f.notices("b"), ["Something went wrong in Codync, so this turn stopped. Send a message to go on."]);
    f.send_user("thanks").await;
    f.until(|| f.finals("b") == ["reply: thanks"] && f.idle("b")).await;
    assert_eq!(f.prompts().len(), 3, "the turn that broke twice isn't tried again");
    f.shutdown().await;
}

/// A turn on a page isn't one a new host goes on with either.
#[tokio::test]
async fn who_asked_a_bot_hears_that_its_actor_broke() {
    let f = Fixture::new();
    let receipt = f.message("BLOCK review these changes").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    f.breaks(&chats::id(&f.conversation(&receipt), "b")).await;
    f.until(|| f.ended(&receipt, "failed") && f.heard("a", 1)).await;
    f.shutdown().await;
}

#[tokio::test]
async fn a_task_whose_thread_breaks_twice_fails_and_its_bot_hears_why() {
    let f = Fixture::new();
    f.holds_on("b");
    let thread = f.gives_a_task("b").await;
    f.breaks(&thread).await;
    f.until(|| f.prompts().len() == 2).await;
    assert_eq!(f.task("b")["status"], "working");
    f.breaks(&thread).await;
    f.until(|| f.task("b")["status"] == "failed").await;
    let why = "something went wrong in Codync while it worked";
    f.until(|| f.all_prompts_of("b").iter().any(|prompt| prompt.contains(why))).await;
    f.shutdown().await;
}

/// A thread that is let go of while its next actor waits leaves nothing that says it works.
#[tokio::test]
async fn a_thread_let_go_of_after_its_actor_broke_works_no_more() {
    let f = Fixture::new();
    let thread = f.gives_a_task("b").await;
    f.breaks(&thread).await;
    f.hub.stop_actor(&thread);
    f.until(|| !f.hub.runtime(&thread).turn_runs()).await;
    assert_eq!(f.prompts().len(), 1, "no other actor takes its place");
    f.shutdown().await;
}
