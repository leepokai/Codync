//! Kimi Code's compactions (MoonshotAI/kimi-code#6974, docs/upstream-agents/kimi-code.md). It tells of them in chat
//! text where ACP has `compaction_update`. Version 2.11 can answer before it finishes. Version 2.12 waits for
//! settlement, which also covers cancellation. Only the completion event confirms success.

use super::{Acp, INTERNAL_ERROR, NO_ANSWER, Pending, Waiter};
use crate::LockExt;
use crate::compaction::{self, LONGEST};
use crate::events::CompactionState;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::Instant;

/// Its name in its answer to `initialize`.
const NAME: &str = "Kimi Code CLI";

/// How its words begin as a compaction does: asked for, asked for while it runs a turn by itself, or its own at its
/// limit.
const BEGAN: [&str; 3] =
    ["Context compaction started — ", "Context compaction scheduled — ", "Compacting conversation context"];
// interface-text-ok: Kimi Code's words, read here
const DONE: &str = "Compaction completed.";
/// Said of one that failed, too; the reason then follows at once, where it tells one.
// interface-text-ok: Kimi Code's words, read here
const CANCELLED: &str = "Compaction cancelled.";
const FAILED: &str = "Compaction failed: ";
/// Nothing began.
const REFUSED: &str = "/compact failed: ";

/// How long the reason why one failed may take to come.
const REASON: Duration = Duration::from_millis(250);

/// What a prompt of the compact command waits for.
pub(super) struct Asked {
    session: String,
    kept: Option<Kept>,
}

/// The agent's answer, which came before the compaction was over.
struct Kept {
    answer: Value,
    /// When something was last heard of the session.
    heard: Instant,
}

impl Asked {
    /// What request `method` waits for, if it is a prompt of the compact command.
    pub(super) fn by(method: &str, params: &Value) -> Option<Self> {
        let asks = method == "session/prompt" && compaction::asked(&params["prompt"]);
        let session = params["sessionId"].as_str().filter(|_| asks)?;
        Some(Self { session: session.to_owned(), kept: None })
    }
}

/// What Kimi Code said of its sessions' compactions; nothing of another agent.
#[derive(Default)]
pub(super) struct Compactions {
    kimi: bool,
    latest: HashMap<String, Latest>,
}

/// A session's latest compaction.
struct Latest {
    id: String,
    runs: bool,
}

/// The end of a session's compaction.
pub(super) struct Ended {
    session: String,
    state: CompactionState,
}

impl Compactions {
    /// Takes the agent's `answer` to a request: the one to `initialize` says who it is.
    pub(super) fn meet(&mut self, answer: &Value) {
        self.kimi |= answer["agentInfo"]["name"] == NAME;
    }

    /// A `session/update`'s `params`: words on a compaction become the update they stand for, and one it sends itself
    /// counts as it is. The end they tell of, if they do.
    pub(super) fn update(&mut self, params: &mut Value, pending: &Pending) -> Option<Ended> {
        if !self.kimi {
            return None;
        }
        let session = params["sessionId"].as_str()?.to_owned();
        let runs = self.runs(&session);
        if runs {
            heard(&session, pending);
        }
        let update = params.get_mut("update")?;
        let (id, state) = if update["sessionUpdate"] == "compaction_update" {
            (update["compactionId"].as_str()?.to_owned(), CompactionState::parse(update["status"].as_str()))
        } else {
            let (state, error) = said(update, runs)?;
            // The reason is of the one that just failed.
            let same = runs || error.is_some();
            let known = self.latest.get(&session).filter(|_| same).map(|latest| latest.id.clone());
            let id = known.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            *update = json!({"sessionUpdate": "compaction_update", "compactionId": id, "status": state.as_str()});
            if let Some(error) = error {
                update["error"] = error.into();
            }
            (id, state)
        };
        self.latest.insert(session.clone(), Latest { id, runs: state == CompactionState::Running });
        (runs && state != CompactionState::Running).then_some(Ended { session, state })
    }

    fn runs(&self, session: &str) -> bool {
        self.latest.get(session).is_some_and(|latest| latest.runs)
    }

    /// Keeps `answer`, the agent's to request `id`, while the compaction that request asked for runs. Whether it does.
    pub(super) fn keep(&self, id: i64, answer: &Value, pending: &Pending) -> bool {
        {
            let mut waiting = pending.locked();
            let asked = waiting.get_mut(&id).and_then(|waiter| waiter.compaction.as_mut());
            let Some(asked) = asked.filter(|asked| self.runs(&asked.session)) else { return false };
            asked.kept = Some(Kept { answer: answer.clone(), heard: Instant::now() });
        }
        tokio::spawn(give_up(id, pending.clone()));
        true
    }
}

impl Ended {
    /// Answers who asked for the compaction, once its reason came where it failed.
    pub(super) fn answer(self, pending: &Pending) {
        if self.state == CompactionState::Done {
            return answer(&self.session, pending);
        }
        let pending = pending.clone();
        tokio::spawn(async move {
            tokio::time::sleep(REASON).await;
            answer(&self.session, &pending);
        });
    }
}

/// Kimi 2.11 omits the ID on local status text. In 2.12 each such chunk has its own local UUID.
/// Model messages have other IDs, even when quoting the exact status text.
fn said(update: &Value, runs: bool) -> Option<(CompactionState, Option<String>)> {
    let id = &update["messageId"];
    let local = id.is_null()
        || id.as_str().and_then(|s| s.strip_prefix("local_")).is_some_and(|s| uuid::Uuid::try_parse(s).is_ok());
    let own = update["sessionUpdate"] == "agent_message_chunk" && local;
    let words = update["content"]["text"].as_str().filter(|_| own)?;
    if BEGAN.iter().any(|began| words.starts_with(began)) {
        return Some((CompactionState::Running, None));
    }
    if words.starts_with(DONE) {
        return Some((CompactionState::Done, None));
    }
    if words == CANCELLED {
        return Some((CompactionState::Failed, None));
    }
    // One refused because another runs says nothing of that one.
    let error = words.strip_prefix(FAILED).or_else(|| words.strip_prefix(REFUSED).filter(|_| !runs))?;
    Some((CompactionState::Failed, Some(error.to_owned())))
}

/// Something was heard of `session`, whose compaction runs.
fn heard(session: &str, pending: &Pending) {
    for asked in pending.locked().values_mut().filter_map(|waiter| waiter.compaction.as_mut()) {
        if let Some(kept) = asked.kept.as_mut().filter(|_| asked.session == session) {
            kept.heard = Instant::now();
        }
    }
}

/// Hands on the answers kept for the compaction of `session`.
fn answer(session: &str, pending: &Pending) {
    let over = |waiter: &Waiter| {
        waiter.compaction.as_ref().is_some_and(|asked| asked.session == session && asked.kept.is_some())
    };
    for (_, waiter) in pending.locked().extract_if(|_, waiter| over(waiter)) {
        if let Some(kept) = waiter.compaction.and_then(|asked| asked.kept) {
            let _ = waiter.answer.send(Ok(kept.answer));
        }
    }
}

/// Fails request `id`, whose answer is kept, once nothing was heard of its session for [`LONGEST`].
async fn give_up(id: i64, pending: Pending) {
    loop {
        let kept = |waiter: &Waiter| waiter.compaction.as_ref()?.kept.as_ref().map(|kept| kept.heard);
        let Some(heard) = pending.locked().get(&id).and_then(kept) else { return };
        if heard.elapsed() >= LONGEST {
            break;
        }
        tokio::time::sleep_until(heard + LONGEST).await;
    }
    let waiter = pending.locked().remove(&id);
    if let Some(waiter) = waiter {
        let message = "it never said that it was done summarizing the conversation";
        let error = json!({"code": INTERNAL_ERROR, "message": message, "data": {"errorKind": NO_ANSWER}});
        let _ = waiter.answer.send(Err(error));
    }
}

impl Acp {
    /// Whether the agent answered request `id` already but still runs the compaction it asked for, which no cancel
    /// reaches: only stopping the agent does ([`kimi`](self)).
    pub fn compacts_on(&self, id: i64) -> bool {
        let kept = |waiter: &Waiter| waiter.compaction.as_ref().is_some_and(|asked| asked.kept.is_some());
        self.pending.locked().get(&id).is_some_and(kept)
    }
}

#[cfg(test)]
mod tests {
    //! On the lines Kimi Code 2.11.0 wrote against a scripted model server.

    use super::super::{Dispatched, Heard, Incoming, dispatch};
    use super::*;
    use crate::events::{Compaction, Event};
    use std::sync::Weak;
    use tokio::sync::{mpsc, oneshot};

    const STARTED: &str =
        "Context compaction started — it runs in the background and the compacted context applies once it finishes.";
    const SCHEDULED: &str = "Context compaction scheduled — it will run right after the current turn finishes.";
    const COMPLETED: &str =
        "Compaction completed.\n- Messages compacted: 5\n- Tokens before: 14,528\n- Tokens after: 24,287";

    type Waits = oneshot::Receiver<Result<Value, Value>>;

    /// An app's side of an agent, whose lines are given to it.
    struct App {
        heard: Heard,
        inbox: (mpsc::UnboundedSender<Incoming>, mpsc::UnboundedReceiver<Incoming>),
        pending: Pending,
        asked: i64,
    }

    impl App {
        /// It asked the agent, `name`, to `initialize`.
        fn of(name: &str) -> Self {
            let mut app = Self {
                heard: Heard::default(),
                inbox: mpsc::unbounded_channel(),
                pending: Pending::default(),
                asked: 0,
            };
            app.asks("initialize", &json!({}));
            app.reads(
                &json!({"id": 1, "result": {"protocolVersion": 1, "agentInfo": {"name": name, "version": "2.11.0"}}}),
            );
            app
        }

        fn asks(&mut self, method: &str, params: &Value) -> Waits {
            let (answer, waits) = oneshot::channel();
            self.asked += 1;
            let compaction = Asked::by(method, params);
            self.pending.locked().insert(self.asked, Waiter { answer, prompt: method == "session/prompt", compaction });
            waits
        }

        fn sends(&mut self, text: &str) -> Waits {
            self.asks("session/prompt", &json!({"sessionId": "s1", "prompt": [{"type": "text", "text": text}]}))
        }

        fn reads(&mut self, line: &Value) -> Dispatched {
            dispatch(&line.to_string(), &mut self.heard, &self.inbox.0, &self.pending, &Weak::new())
        }

        fn updated(&mut self, update: &Value) {
            self.reads(&json!({"method": "session/update", "params": {"sessionId": "s1", "update": update}}));
        }

        /// The agent's own words, as it has no message for them.
        fn told(&mut self, words: &str) {
            let content = json!({"type": "text", "text": words});
            self.updated(&json!({"sessionUpdate": "agent_message_chunk", "content": content}));
        }

        /// The agent answers the last request.
        fn answered(&mut self) {
            let dispatched = self.reads(&json!({"id": self.asked, "result": {"stopReason": "end_turn"}}));
            assert_eq!(dispatched, Dispatched::Answered(self.asked));
        }

        fn events(&mut self) -> Vec<Event> {
            std::iter::from_fn(|| self.inbox.1.try_recv().ok())
                .map(|incoming| match incoming {
                    Incoming::Update(update) => update.event,
                    other => panic!("an update, not {other:?}"),
                })
                .collect()
        }

        /// The compactions it heard of since, and nothing else.
        fn compactions(&mut self) -> Vec<Compaction> {
            let compaction = |event| match event {
                Event::Compaction(compaction) => compaction,
                other => panic!("a compaction, not {other:?}"),
            };
            self.events().into_iter().map(compaction).collect()
        }
    }

    fn waits_on(answer: &mut Waits) -> bool {
        matches!(answer.try_recv(), Err(oneshot::error::TryRecvError::Empty))
    }

    #[tokio::test]
    async fn the_command_is_answered_once_kimi_has_compacted() {
        for began in [STARTED, SCHEDULED] {
            let mut app = App::of(NAME);
            let mut answer = app.sends("/compact keep the plan");
            app.told(began);
            app.answered();
            assert!(waits_on(&mut answer), "{began}");
            app.told(COMPLETED);
            assert_eq!(answer.try_recv(), Ok(Ok(json!({"stopReason": "end_turn"}))));
            let told = app.compactions();
            assert_eq!(
                told.iter().map(|c| c.state).collect::<Vec<_>>(),
                [CompactionState::Running, CompactionState::Done]
            );
            assert_eq!(told[0].id, told[1].id, "the same one");
            // The next is another one.
            app.told(STARTED);
            assert_ne!(app.compactions()[0].id, told[0].id);
        }
    }

    #[tokio::test]
    async fn kimis_local_chunks_distinguish_a_completed_command_from_a_cancelled_one() {
        for (last, state, stop) in
            [(COMPLETED, CompactionState::Done, "end_turn"), (CANCELLED, CompactionState::Failed, "cancelled")]
        {
            let mut app = App::of(NAME);
            let mut answer = app.sends("/compact");
            for text in ["Compacting conversation context…", last] {
                app.updated(
                    &json!({"sessionUpdate":"agent_message_chunk","messageId":format!("local_{}", uuid::Uuid::new_v4()),
                    "content":{"type":"text","text":text}}),
                );
            }
            app.reads(&json!({"id":app.asked, "result":{"stopReason":stop}}));
            assert_eq!(answer.try_recv(), Ok(Ok(json!({"stopReason":stop}))));
            let events = app.compactions();
            assert_eq!(events.iter().map(|e| e.state).collect::<Vec<_>>(), [CompactionState::Running, state]);
            assert_eq!(events[0].id, events[1].id);
        }
    }

    /// The reason comes behind the words that it is over, and the app hears it before the answer.
    #[tokio::test(start_paused = true)]
    async fn one_that_failed_is_answered_with_its_reason() {
        let mut app = App::of(NAME);
        let mut answer = app.sends("/compact");
        app.told(STARTED);
        app.answered();
        app.told(CANCELLED);
        app.told("Compaction failed: APIConnectionError: fetch failed");
        assert!(waits_on(&mut answer));
        assert_eq!(answer.await, Ok(Ok(json!({"stopReason": "end_turn"}))));
        let told = app.compactions();
        let said: Vec<_> = told.iter().map(|c| (c.state, c.error.as_deref())).collect();
        let why = Some("APIConnectionError: fetch failed");
        assert_eq!(
            said,
            [(CompactionState::Running, None), (CompactionState::Failed, None), (CompactionState::Failed, why)]
        );
        assert!(told.iter().all(|c| c.id == told[0].id), "all of one: {told:?}");
    }

    #[tokio::test]
    async fn one_that_never_began_says_why_at_once() {
        let mut app = App::of(NAME);
        let mut answer = app.sends("/compact");
        app.told("/compact failed: No messages to compact in current history.");
        app.answered();
        assert_eq!(answer.try_recv(), Ok(Ok(json!({"stopReason": "end_turn"}))));
        let told = app.compactions();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].state, CompactionState::Failed);
        assert_eq!(told[0].error.as_deref(), Some("No messages to compact in current history."));
    }

    /// Asked for while one runs, it is refused: that one goes on, and is what the command waits for.
    #[tokio::test]
    async fn one_asked_for_beside_another_waits_for_that_one() {
        let mut app = App::of(NAME);
        app.told("Compacting conversation context…");
        let mut answer = app.sends("/compact");
        app.told("/compact failed: A compaction is already running. Wait for it to finish, then retry.");
        app.answered();
        assert!(waits_on(&mut answer));
        app.told(COMPLETED);
        assert!(!waits_on(&mut answer));
        let kinds: Vec<_> = app.events().iter().map(std::mem::discriminant).collect();
        assert_eq!(kinds.len(), 3);
        assert!(kinds[0] == kinds[2] && kinds[0] != kinds[1], "its refusal stays text");
    }

    /// As ACP has it and Kimi may once do, too: its updates then say when it is over.
    #[tokio::test]
    async fn a_compaction_told_as_acp_has_it_is_waited_for_as_well() {
        let mut app = App::of(NAME);
        let mut answer = app.sends("/compact");
        let update =
            |status: &str| json!({"sessionUpdate": "compaction_update", "compactionId": "k1", "status": status});
        app.updated(&update("in_progress"));
        app.told(STARTED);
        app.answered();
        assert!(waits_on(&mut answer));
        app.updated(&update("completed"));
        assert!(!waits_on(&mut answer));
        assert!(app.compactions().iter().all(|c| c.id == "k1"), "all of one");
    }

    #[tokio::test]
    async fn an_ordinary_prompt_doesnt_wait_for_a_compaction() {
        let mut app = App::of(NAME);
        let mut answer = app.sends("hello");
        app.told("Compacting conversation context…");
        app.answered();
        assert!(!waits_on(&mut answer));
    }

    /// The same words from the model (its text names its message), or from another agent.
    #[tokio::test]
    async fn only_kimis_own_words_count() {
        let mut kimi = App::of(NAME);
        for words in [STARTED, COMPLETED] {
            let content = json!({"type": "text", "text": words});
            for id in ["msg_0_1", "local_invalid"] {
                kimi.updated(&json!({"sessionUpdate": "agent_message_chunk", "messageId": id, "content": content}));
            }
        }
        let mut other = App::of("OpenCode");
        let mut answer = other.sends("/compact");
        other.told(STARTED);
        other.answered();
        assert!(!waits_on(&mut answer), "another agent's answer stands");
        other.told(COMPLETED);
        for event in kimi.events().into_iter().chain(other.events()) {
            assert!(matches!(event, Event::Text { .. }), "{event:?}");
        }
    }

    /// An end told in words this doesn't know. A turn of its own that it finishes first may take longer.
    #[tokio::test(start_paused = true)]
    async fn an_end_never_told_fails_the_command_once_nothing_more_is_heard() {
        let mut app = App::of(NAME);
        let mut answer = app.sends("/compact");
        app.told(SCHEDULED);
        app.answered();
        tokio::time::advance(LONGEST * 2 / 3).await;
        app.updated(&json!({"sessionUpdate": "usage_update", "used": 14_781, "size": 262_144}));
        tokio::time::advance(LONGEST * 2 / 3).await;
        tokio::task::yield_now().await;
        assert!(waits_on(&mut answer), "it was heard of since");
        let error = answer.await.expect("answered").expect_err("it never said that it was done");
        assert_eq!(error["data"]["errorKind"], NO_ANSWER);
    }
}
