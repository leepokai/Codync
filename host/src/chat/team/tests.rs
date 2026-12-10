use super::*;
use crate::LockExt;
use crate::hub::BotStatus;
use crate::store::Store;
use std::path::PathBuf;
use std::time::Duration;

pub(super) struct Fixture {
    pub(super) hub: Arc<Hub>,
    dir: PathBuf,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("codync-team-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self::open(dir)
    }

    /// The host over `dir`'s store and bots, started as a host process starts.
    fn open(dir: PathBuf) -> Self {
        let store = Store::open(&dir.join("test.db")).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        for id in ["a", "b", "c"] {
            let cwd = dir.join(id);
            std::fs::create_dir_all(&cwd).unwrap();
            let cfg: BotConfig = serde_json::from_value(json!({
                "id": id, "name": id, "backend": "fixture", "cwd": cwd,
                "command": codync_agent::shell::python(&agent),
                // Each answers requests from its box, one thread at a time.
                "notify": false, "maxThreads": 1,
            }))
            .unwrap();
            store.save_bot(&cfg).unwrap();
        }
        let hub = Hub::new(
            store,
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(&dir).unwrap(),
            "test-token".into(),
            19222,
        );
        hub.start().unwrap();
        let f = Self { hub, dir };
        f.sending("a");
        f
    }

    /// `bot` is in a turn of its own, so it may send; its replies start real turns that end this.
    fn sending(&self, bot: &str) {
        self.hub.set_runtime(bot, |r| r.status = BotStatus::Working);
        self.hub.team.start_turn(bot, Turn::Chat(0));
    }

    fn message(&self, message: &str) -> Result<Value> {
        call(&self.hub, "a", "a", "message_bot", &json!({"botId": "b", "message": message}))
    }

    /// Every notice of `request` reached `status`: it ended, which `messages` no longer tells once it started.
    fn ended(&self, request: &Value, status: &str) -> bool {
        let notices = self.notices(request);
        !notices.is_empty() && notices.iter().all(|e| e.data["status"] == status)
    }

    fn notices(&self, request: &Value) -> Vec<crate::store::Entry> {
        ["a", "b"]
            .into_iter()
            .flat_map(|bot| self.hub.store.history(bot, i64::MAX, 200).unwrap())
            .filter(|e| e.data["delegationId"] == request["requestId"])
            .collect()
    }

    async fn send_user(&self, text: &str) -> Value {
        self.send_to("b", text).await
    }

    /// The user's message in `bot`'s chat.
    async fn send_to(&self, bot: &str, text: &str) -> Value {
        let sent = crate::api::dispatch(
            &self.hub,
            &crate::api::devices::Caller::Local,
            "send",
            json!({"botId": bot, "text": text}),
        )
        .await;
        sent.unwrap()
    }

    pub(super) async fn until(&self, condition: impl Fn() -> bool) {
        // Generous: Windows runners need several seconds to run 16 queued turns.
        tokio::time::timeout(Duration::from_secs(30), async {
            while !condition() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| {
            let state = |bot: &str| (self.status(bot), self.prompts_of(bot), self.finals(bot));
            panic!("fixture condition timed out: a {:?}, b {:?}, c {:?}", state("a"), state("b"), state("c"))
        });
    }

    /// `bot`'s chat and its box are at rest: no turn runs, no task works or waits.
    fn idle(&self, bot: &str) -> bool {
        self.status(bot) == BotStatus::Idle
    }

    /// How `bot` stands, its box's threads included.
    fn status(&self, bot: &str) -> BotStatus {
        let Some(row) = self.hub.store.bot(bot).unwrap() else { return BotStatus::Idle };
        crate::chat::work::outside(&self.hub, &row.config, &self.hub.runtime(bot)).0
    }

    /// The thread of `bot`'s that worked its box last.
    fn thread(&self, bot: &str) -> String {
        let threads = self.hub.store.thread_bots().unwrap().into_iter().map(|row| row.config);
        let mut of_bot: Vec<BotConfig> = threads.filter(|t| t.thread_of.as_deref() == Some(bot)).collect();
        of_bot.sort_by(|x, y| x.id.cmp(&y.id));
        of_bot.pop().expect("a thread of the bot").id
    }

    /// How many tasks wait in `bot`'s box: a request is there once `bot`'s actor has taken it.
    fn waiting(&self, bot: &str) -> usize {
        let tasks: Vec<Value> = self.hub.store.kv_get_json(&format!("work.{bot}")).unwrap_or_default();
        tasks.iter().filter(|t| t["status"] == "waiting").count()
    }

    /// The user stops everything in `bot`'s box.
    pub(super) fn stop_box(&self, bot: &str) {
        crate::chat::work::stop(&self.hub, bot, None).unwrap();
    }

    /// `bot` has taken `n` turns of replies (or requests) and finished the last: a turn's prompt is
    /// logged only once it is running, so idle afterwards means done.
    fn took(&self, bot: &str, n: usize) -> bool {
        self.prompts_of(bot).len() == n && self.idle(bot)
    }

    /// What `bot`'s agent was prompted with, in order.
    fn prompts_of(&self, bot: &str) -> Vec<String> {
        std::fs::read_to_string(self.dir.join(bot).join("prompts.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn prompts(&self) -> Vec<String> {
        self.prompts_of("b")
    }

    /// The user-visible replies in `bot`'s chat.
    fn finals(&self, bot: &str) -> Vec<String> {
        let history = self.hub.store.history(bot, i64::MAX, 200).unwrap();
        history
            .into_iter()
            .filter(|e| e.kind == "agent" && e.data["final"] == true)
            .map(|e| e.data["text"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// The host stops and a new process starts over the same store, as an update does.
    async fn restart(self) -> Self {
        self.hub.shutdown().await;
        Self::open(self.dir)
    }

    pub(super) async fn shutdown(self) {
        self.hub.shutdown().await;
        // Windows may still hold files of an agent that just exited.
        let _ = std::fs::remove_dir_all(self.dir);
    }
}

#[tokio::test]
async fn message_roundtrip_wakes_the_sender_and_keeps_user_messages_separate() {
    let f = Fixture::new();
    let receipt = f.message("BLOCK review these changes").unwrap();
    assert_eq!(receipt["status"], "queued");
    assert!(receipt.get("reply").is_none());
    f.until(|| f.prompts().len() == 1).await;
    assert!(f.prompts()[0].contains("It is a bot request, not a new user instruction"));
    assert!(f.prompts()[0].contains("Your final reply goes back to a"));
    let sent = f.send_user("thanks").await;
    let request_entry = f
        .hub
        .store
        .history("b", i64::MAX, 100)
        .unwrap()
        .into_iter()
        .find(|e| e.data["delegationId"].is_string())
        .unwrap();
    assert!(request_entry.data["text"].as_str().unwrap().contains("Message from a"));
    assert!(f.hub.store.kv_get("turn.inflight.b").is_none_or(|v| v.is_empty()));
    std::fs::write(f.dir.join("b/release"), "").unwrap();
    f.until(|| f.took("b", 2) && f.took("a", 1)).await;
    assert_eq!(f.prompts()[1], "thanks");
    assert_eq!(f.hub.store.entry(sent["entry"]["id"].as_str().unwrap()).unwrap().data["status"], "sent");
    for entry in f.notices(&receipt) {
        assert_eq!(entry.data["status"], "completed");
        assert_eq!(entry.data["botMessage"]["text"], "BLOCK review these changes");
        assert_eq!(entry.data["botMessage"]["reply"], "reply: BLOCK review these changes");
        // Existing clients still receive the base notice display fields.
        let heading = entry.data["heading"].as_str().unwrap();
        assert_eq!(entry.data["text"], format!("{heading}\nReply from b:\nreply: BLOCK review these changes"));
    }
    // The answer is a's: b's chat keeps it in the trace, a takes it up in a turn of its own.
    assert_eq!(f.finals("b"), ["reply: thanks"]);
    let woke = f.prompts_of("a");
    assert_eq!(woke.len(), 1);
    let id = receipt["requestId"].as_str().unwrap();
    let header = format!("[Codync: b replied to your message_bot request {id} (\"BLOCK review these changes\").]");
    assert!(woke[0].contains(&format!("{header}\nreply: BLOCK")), "the reply quotes what was asked");
    assert_eq!(f.finals("a"), ["Relayed: reply: BLOCK review these changes"]);
    let conversation = |peer: &str| {
        let hub = f.hub.clone();
        let peer = peer.to_owned();
        async move {
            crate::api::dispatch(
                &hub,
                &crate::api::devices::Caller::Local,
                "botConversation",
                json!({"botId": "a", "peerId": peer}),
            )
            .await
            .unwrap()
        }
    };
    assert_eq!(conversation("b").await["entries"].as_array().unwrap().len(), 1);
    assert_eq!(conversation("c").await["entries"].as_array().unwrap().len(), 0);
    let servers: Value = serde_json::from_slice(&std::fs::read(f.dir.join("b/servers.json")).unwrap()).unwrap();
    assert!(servers.as_array().unwrap().iter().any(|s| s["name"] == "team"));
    f.shutdown().await;
}

#[tokio::test]
async fn permission_cards_still_require_the_recipients_approval_and_a_request_messages_no_one() {
    let f = Fixture::new();
    let receipt = f.message("PERMISSION inspect the project").unwrap();
    f.until(|| f.status("b") == BotStatus::NeedsYou).await;
    // Its reply goes back to a: a message from this turn would be answered elsewhere instead.
    let thread = f.thread("b");
    let back = call(&f.hub, &thread, &thread, "message_bot", &json!({"botId": "c", "message": "pass it on"}));
    assert!(back.unwrap_err().to_string().contains("answering another bot's request"));
    // Running, the request no longer holds a's place.
    assert_eq!(f.hub.team.0.locked().messages, 0);
    let card = f.hub.store.history("b", i64::MAX, 100).unwrap().into_iter().find(|e| e.kind == "permission").unwrap();
    crate::api::dispatch(
        &f.hub,
        &crate::api::devices::Caller::Local,
        "respondPermission",
        json!({"entryId": card.id, "optionId": "allow"}),
    )
    .await
    .unwrap();
    f.until(|| f.took("a", 1) && f.took("b", 1)).await;
    assert!(f.notices(&receipt).iter().all(|e| e.data["status"] == "completed"));
    assert_eq!(f.finals("a"), ["Relayed: reply: PERMISSION inspect the project"]);
    assert_eq!(f.finals("b"), Vec::<String>::new());
    assert_eq!(f.prompts_of("c"), Vec::<String>::new());
    f.shutdown().await;
}

#[tokio::test]
async fn message_returns_before_approval_and_survives_sender_stop() {
    let f = Fixture::new();
    let receipt = f.message("PERMISSION BLOCK independent work").unwrap();
    f.until(|| f.status("b") == BotStatus::NeedsYou).await;
    let notices = f.notices(&receipt);
    assert_eq!(notices.len(), 2);
    for entry in &notices {
        assert_eq!(entry.kind, "notice");
        assert_eq!(entry.data["sourceBotId"], "a");
        assert_eq!(entry.data["targetBotId"], "b");
        assert_eq!(entry.data["status"], "sent");
        assert_eq!(entry.data["botMessage"]["sourceBotId"], "a");
        assert_eq!(entry.data["botMessage"]["targetBotId"], "b");
        assert!(entry.data["botMessage"]["text"].is_string());
    }
    assert!(notices.iter().any(|e| e.data["heading"].as_str().unwrap().starts_with("Messaged b:")));
    assert!(notices.iter().any(|e| e.data["heading"].as_str().unwrap().starts_with("Message from a:")));
    f.hub.send_cmd("a", Cmd::Stop).unwrap();
    f.until(|| !f.hub.team.0.locked().active.contains_key("a")).await;
    let card = f.hub.store.history("b", i64::MAX, 100).unwrap().into_iter().find(|e| e.kind == "permission").unwrap();
    assert_eq!(f.hub.store.entry(&card.id).unwrap().data["status"], "pending");
    let approval = crate::api::dispatch(
        &f.hub,
        &crate::api::devices::Caller::Local,
        "respondPermission",
        json!({"entryId": card.id, "optionId": "allow"}),
    )
    .await;
    approval.unwrap();
    std::fs::write(f.dir.join("b/release"), "").unwrap();
    f.until(|| f.took("a", 1)).await;
    assert_eq!(f.hub.team.0.locked().messages, 0);
    for entry in f.notices(&receipt) {
        assert_eq!(entry.data["status"], "completed");
        let heading = entry.data["heading"].as_str().unwrap();
        assert_eq!(entry.data["text"], format!("{heading}\nReply from b:\nreply: PERMISSION BLOCK independent work"));
    }
    for bot in ["a", "b"] {
        assert!(f.hub.store.history(bot, i64::MAX, 100).unwrap().iter().all(|e| e.kind != "user"));
    }
    assert_eq!(f.finals("b"), Vec::<String>::new());
    assert_eq!(f.finals("a"), ["Relayed: reply: PERMISSION BLOCK independent work"]);
    f.shutdown().await;
}

#[tokio::test]
async fn failures_reach_the_sender_and_release_capacity() {
    let f = Fixture::new();
    // A thread that ends without a word is asked for its report (`chat::work`), which goes back as the reply.
    for (n, (message, status)) in
        [("FAIL agent error", "failed"), ("REFUSE requested refusal", "failed"), ("EMPTY no report", "completed")]
            .into_iter()
            .enumerate()
    {
        let receipt = f.message(message).unwrap();
        f.until(|| f.took("a", n + 1)).await;
        assert_eq!(f.hub.team.0.locked().messages, 0);
        assert!(f.notices(&receipt).iter().all(|e| e.data["status"] == status), "{message}");
        f.sending("a");
    }
    f.hub.update_bot(&json!({"id": "b", "command": "/codync-nonexistent-test-agent"})).unwrap();
    let receipt = f.message("startup failure").unwrap();
    f.until(|| f.took("a", 4)).await;
    assert!(
        f.notices(&receipt)
            .iter()
            .all(|e| e.data["status"] == "failed"
                && e.data["text"].as_str().unwrap().contains("couldn't start recipient"))
    );
    let woke = f.prompts_of("a");
    assert_eq!(woke.len(), 4);
    for n in [0, 1, 3] {
        assert!(woke[n].contains("[Codync: b couldn't finish your message_bot request"), "{woke:?}");
    }
    assert!(woke[2].contains("[Codync: b replied to your message_bot request"), "{woke:?}");
    assert!(woke[3].contains("couldn't start recipient"));
    f.shutdown().await;
}

#[tokio::test]
async fn recipient_stop_cancels_queued_messages_before_execution() {
    let f = Fixture::new();
    // One thread at a time: the requests after this one wait in the box.
    f.message("BLOCK running work").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    let first = f.message("must never run").unwrap();
    let second = f.message("also must never run").unwrap();
    f.until(|| f.waiting("b") == 2).await;
    f.stop_box("b");
    f.until(|| f.hub.team.0.locked().messages == 0 && f.idle("b")).await;
    for receipt in [&first, &second] {
        let notices = f.notices(receipt);
        assert_eq!(notices.len(), 2);
        assert!(notices.iter().all(|e| e.data["status"] == "cancelled"
            && e.data["text"].as_str().unwrap().ends_with("Cancelled before execution.")));
    }
    // The sender hears that both were cancelled, though the user stopped them (#534).
    let heard = |receipt: &Value| {
        let id = receipt["requestId"].as_str().unwrap().to_owned();
        move |prompts: &[String]| {
            prompts.iter().any(|p| p.contains(&format!("couldn't finish your message_bot request {id}")))
        }
    };
    let (first_heard, second_heard) = (heard(&first), heard(&second));
    f.until(|| f.idle("a") && first_heard(&f.prompts_of("a")) && second_heard(&f.prompts_of("a"))).await;
    assert!(f.prompts_of("a").iter().all(|p| !p.contains("[Codync: b replied")));
    let woken = f.prompts_of("a").len();
    f.sending("a");
    let later = f.message("new work after Stop").unwrap();
    f.until(|| f.took("a", woken + 1)).await;
    assert_eq!(f.prompts().len(), 2);
    assert!(f.prompts()[1].ends_with("\n\nnew work after Stop"));
    assert!(f.notices(&later).iter().all(|e| e.data["status"] == "completed"));
    f.shutdown().await;
}

#[tokio::test]
async fn recipient_stop_cancels_running_message_and_releases_capacity() {
    let f = Fixture::new();
    let receipt = f.message("BLOCK running work").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    f.stop_box("b");
    f.until(|| f.ended(&receipt, "cancelled")).await;
    assert_eq!(f.hub.team.0.locked().messages, 0);
    assert!(f.notices(&receipt).iter().all(|e| e.data["status"] == "cancelled"
        && e.data["text"].as_str().unwrap().contains("Partial work may have happened")));
    // The sender hears it was stopped, though the user stopped it (#534).
    f.until(|| f.took("a", 1)).await;
    let id = receipt["requestId"].as_str().unwrap();
    assert!(f.prompts_of("a")[0].contains(&format!("b couldn't finish your message_bot request {id}")));
    assert!(f.prompts_of("a")[0].contains("Recipient stopped"));
    f.shutdown().await;
}

#[tokio::test]
async fn replies_that_arrive_while_the_sender_works_are_one_turn() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    f.message("first").unwrap();
    call(&f.hub, "a", "a", "message_bot", &json!({"botId": "c", "message": "second"})).unwrap();
    f.until(|| f.took("b", 1) && f.took("c", 1)).await;
    std::fs::write(f.dir.join("a/release"), "").unwrap();
    f.until(|| f.took("a", 2)).await;
    let woke = &f.prompts_of("a")[1];
    assert!(woke.contains("[Codync: b replied") && woke.contains("[Codync: c replied"), "{woke}");
    f.shutdown().await;
}

#[tokio::test]
async fn stopping_the_sender_drops_the_replies_queued_for_it() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    let receipt = f.message("work").unwrap();
    f.until(|| f.took("b", 1)).await;
    f.hub.send_cmd("a", Cmd::Stop).unwrap();
    f.until(|| f.idle("a")).await;
    // Both notices still show the outcome.
    assert!(f.notices(&receipt).iter().all(|e| e.data["status"] == "completed"));
    f.send_to("a", "next").await;
    f.until(|| f.took("a", 2)).await;
    assert_eq!(f.prompts_of("a")[1], "next");
    f.shutdown().await;
}

/// Requests wait in b's box in the order they came, whoever sent them, and never cross the user's messages, which wait
/// in b's chat and go together as its next turn.
#[tokio::test]
async fn requests_from_several_senders_keep_fifo_and_user_batch_boundaries() {
    let f = Fixture::new();
    f.sending("c");
    f.send_user("BLOCK current turn").await;
    f.until(|| f.prompts().len() == 1).await;
    f.send_user("first user").await;
    f.send_user("second user").await;
    let first = f.message("first message").unwrap();
    let from_c = call(&f.hub, "c", "c", "message_bot", &json!({"botId": "b", "message": "message from c"}));
    let second = f.message("second message").unwrap();
    f.send_user("third user").await;
    f.send_user("fourth user").await;
    // Like the user's messages, the requests wait for b's own turn to end (`dispatch::capacity`).
    std::fs::write(f.dir.join("b/release"), "").unwrap();
    let both = || {
        let a = f.finals("a").join(" | ");
        a.contains("reply: first message") && a.contains("reply: second message")
    };
    f.until(|| f.took("b", 5) && f.took("c", 1) && both() && f.idle("a")).await;
    // The chat's turn and the box's threads run side by side: each keeps its own order.
    let prompts = f.prompts();
    let requests: Vec<&String> = prompts.iter().filter(|p| p.contains("bot request")).collect();
    assert!(requests[0].ends_with("\n\nfirst message"), "{prompts:?}");
    assert!(requests[1].ends_with("\n\nmessage from c"), "{prompts:?}");
    assert!(requests[2].ends_with("\n\nsecond message"), "{prompts:?}");
    assert!(prompts.contains(&"first user\n\nsecond user\n\nthird user\n\nfourth user".to_owned()), "{prompts:?}");
    for receipt in [&first, &from_c.unwrap(), &second] {
        assert!(f.notices(receipt).iter().all(|e| e.data["status"] == "completed"));
    }
    // Each reply goes to the bot that asked; a's may come in one turn or two.
    assert!(!f.finals("a").join(" | ").contains("message from c"));
    assert_eq!(f.finals("c"), ["Relayed: reply: message from c"]);
    f.shutdown().await;
}

#[tokio::test]
async fn failed_message_admission_never_executes_or_leaks_capacity() {
    let f = Fixture::new();
    let db = rusqlite::Connection::open(f.dir.join("test.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_message BEFORE INSERT ON entries
        WHEN NEW.bot_id = 'b' AND NEW.kind = 'notice'
        BEGIN SELECT RAISE(ABORT, 'fixture save failure'); END;",
    )
    .unwrap();
    let result = f.message("cannot save recipient notice");
    assert!(result.is_err());
    assert_eq!(f.hub.team.0.locked().messages, 0);
    let history = f.hub.store.history("a", i64::MAX, 100).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].data["status"], "cancelled");
    db.execute_batch("DROP TRIGGER reject_message;").unwrap();
    f.hub.send_cmd("b", Cmd::Shutdown).unwrap();
    f.until(|| f.hub.send_cmd("b", Cmd::RefreshTools).is_err()).await;
    let result = f.message("recipient actor has exited");
    assert!(result.is_err());
    assert_eq!(f.hub.team.0.locked().messages, 0);
    assert_eq!(f.prompts().len(), 0);
    assert!(f.hub.store.history("a", i64::MAX, 100).unwrap().iter().all(|e| e.data["status"] == "cancelled"));
    drop(db);
    f.shutdown().await;
}

/// #386, #617: a chain paused near the usage limit leaves the user one notice in the paused bot's chat, whose Continue
/// sends the bot "Continue" as the user (a fresh chain), once.
#[tokio::test]
async fn a_usage_pause_leaves_the_user_a_notice() {
    let f = Fixture::new();
    let lead = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { backend: "claude".into(), pause_near_limit: true, ..lead }).unwrap();
    f.hub.claude_usage_for_test(95.0);
    f.hub.team.start_turn("a", Turn::Chat(1));
    let continues = || {
        let history = f.hub.store.history("a", i64::MAX, 100).unwrap();
        history.into_iter().filter(|e| e.kind == "notice" && !e.data["continueChain"].is_null()).collect::<Vec<_>>()
    };
    for _ in 0..2 {
        assert!(f.message("one more handoff").unwrap_err().to_string().contains("near its usage limit"));
    }
    let notices = continues();
    assert_eq!(notices.len(), 1, "one notice a turn, however often the bot tries");
    let press = |id: &str| {
        crate::api::dispatch(&f.hub, &crate::api::devices::Caller::Local, "continueChain", json!({"entryId": id}))
    };
    let sent = || {
        let history = f.hub.store.history("a", i64::MAX, 100).unwrap();
        history.iter().filter(|e| e.kind == "user" && e.data["text"] == "Continue").count()
    };
    // A second paused turn's notice, for the bot whose actor is gone below.
    f.hub.team.start_turn("a", Turn::Chat(1));
    assert!(f.message("one more handoff").is_err());
    let notices = continues();
    assert_eq!(notices.len(), 2);
    // A notice that couldn't be updated refuses the press, and a Continue that couldn't be saved puts the button back:
    // neither sends anything.
    let db = rusqlite::Connection::open(f.dir.join("test.db")).unwrap();
    for trigger in
        ["BEFORE UPDATE ON entries WHEN OLD.kind = 'notice'", "BEFORE INSERT ON entries WHEN NEW.kind = 'user'"]
    {
        db.execute_batch(&format!(
            "CREATE TRIGGER reject_continue {trigger} BEGIN SELECT RAISE(ABORT, 'fixture save failure'); END;"
        ))
        .unwrap();
        assert!(press(&notices[0].id).await.is_err());
        db.execute_batch("DROP TRIGGER reject_continue;").unwrap();
        assert_eq!(continues()[0].data["continueChain"], true, "the button stays to press again");
        assert_eq!(sent(), 0);
    }
    drop(db);
    let entry = press(&notices[0].id).await.unwrap();
    assert_eq!(entry["entry"]["data"]["text"], "Continue");
    assert_eq!(entry["entry"]["kind"], "user", "the user's own message, which starts a fresh chain");
    assert_eq!(continues()[0].data["continueChain"], false, "the button goes");
    assert!(press(&notices[0].id).await.is_err(), "and works once");
    // The hub still lists the bot, but its actor is gone: the saved Continue stays the only one, its button off.
    drop(f.hub.attach_bot_for_test("a"));
    assert!(press(&notices[1].id).await.is_err());
    assert_eq!(continues()[1].data["continueChain"], false, "a saved message never brings the button back");
    assert!(press(&notices[1].id).await.is_err());
    assert_eq!(sent(), 2, "one for each notice");
    f.shutdown().await;
}

/// Fix C end to end: the destination `review_or_refuse` stores on the review is the same one `claim_approved_send`
/// compares, so an approval opened at the 8-hop refusal is actually spendable. A mismatch between the open and claim
/// sites (the old bare `address.to_string()` against the new `network:address`) would leave every approval as
/// `OtherLetter` and the chain closed as approved.
#[tokio::test]
async fn an_approval_opened_at_the_refusal_is_spendable_at_the_send() {
    let f = Fixture::new();
    // `a` is this computer's lead and is reachable; `w` is the blocked bot whose chain hit 8 hops.
    let lead = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { lead: true, ..lead }).unwrap();
    let _lead = f.hub.attach_bot_for_test("a");
    let blocked: BotConfig = serde_json::from_value(json!({"id": "w", "name": "w", "backend": "claude"})).unwrap();
    f.hub.store.save_bot(&blocked).unwrap();
    f.hub.set_hop_review(true).unwrap();
    f.hub.team.start_turn("w", Turn::Chat(8));

    // The refusal path stores the review: the same `destination_of` shape a claim uses.
    let destination = remote::destination_of(&crate::network::Target {
        network: "home".into(),
        address: codync_network::Address { agent: "ada".into(), computer: "desk".into() },
    });
    // The refusal is reported as an error, once the review is open and the lead was told: that is its success path.
    let refused = review_or_refuse(&f.hub, &blocked, "w", "Ada on desk", "the refused letter", 8, &destination)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("the most one can have"), "{refused}");

    let refusal = f.hub.team.refusal_for("w").expect("the refusal opened a review");
    let unrelated = f.hub.team.open_review_if_on("other", 8, "unrelated letter", "to").unwrap();
    f.hub.team.approve(refusal).unwrap();

    // Same letter, same ticket: the approval is spent. A bare address (the old format, which the open site used to
    // store) is a different letter, so a mismatch between the two sites would fail here.
    assert_eq!(
        f.hub.team.claim_approved_send("w", "w", None, "ada@desk", "the refused letter").unwrap(),
        requests::Claimed::OtherLetter,
        "a bare address no longer names the refused letter"
    );
    assert_eq!(
        f.hub.team.claim_approved_send("w", "w", None, &destination, "the refused letter").unwrap(),
        requests::Claimed::Ready(refusal),
        "the destination the refusal stored is the one the send compares"
    );
    assert!(f.hub.team.refusal_open(unrelated), "an unrelated eight-hop chain stays under review");
    assert_eq!(f.hub.team.take_permit("other"), None, "one approved send lifts no unrelated chain");
    f.shutdown().await;
}

#[path = "quota_tests.rs"]
mod quotas;

// Read the handshake, then exit. A process that dies before that line can leave the host waiting on a pipe.
fn exit_after_handshake(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("codync-exit-agent-{name}-{}.py", uuid::Uuid::new_v4()));
    std::fs::write(
        &path,
        "import pathlib, sys\npathlib.Path('primary-ran').write_text('1')\nsys.stdin.reconfigure(encoding='utf-8')\nsys.stdin.readline()\nsys.exit(1)\n",
    )
    .unwrap();
    path
}

fn configure_lead_with_fallback(f: &Fixture, primary: &std::path::Path, fallback: &std::path::Path) {
    let mut cfg = f.hub.store.bot("a").unwrap().unwrap().config;
    cfg.lead = true;
    cfg.command = Some(codync_agent::shell::python(primary));
    cfg.fallbacks = vec![crate::store::Fallback {
        backend: "fixture".into(),
        command: Some(codync_agent::shell::python(fallback)),
        ..crate::store::Fallback::default()
    }];
    f.hub.store.save_bot(&cfg).unwrap();
    // Queued ahead of the wake, so the actor is on the failing command before that turn starts.
    f.hub.send_cmd("a", Cmd::Reconfigure(Box::new(cfg))).unwrap();
}

fn refuse_from_b_at_eight_hops(f: &Fixture, letter: &str) -> u64 {
    f.hub.set_hop_review(true).unwrap();
    let sender = f.hub.store.bot("b").unwrap().unwrap().config;
    f.hub.team.start_turn("b", Turn::Chat(8));
    review_or_refuse(&f.hub, &sender, "b", "peer", letter, 8, "to").unwrap_err();
    f.hub.team.refusal_for("b").expect("the sender's review")
}

/// An approval wake whose first agent exits still reaches the fallback with the chain's hop count and its
/// permit. Dropping both before the fallback retries the same prompt as hop 0, which skips the usage brake and
/// can send with no approval.
#[tokio::test]
async fn an_approval_wake_whose_first_agent_fails_keeps_the_hop_count_and_permit() {
    let f = Fixture::new();
    let primary = exit_after_handshake("primary");
    let team_agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
    configure_lead_with_fallback(&f, &primary, &team_agent);

    f.hub.set_hop_review(true).unwrap();
    let refusal = f.hub.team.open_review("a", 8, "the refused letter", "to").unwrap();
    f.hub.team.approve(refusal).unwrap();
    f.hub
        .send_cmd(
            "a",
            Cmd::RemoteReview { text: "BLOCK approval wake".into(), refusal_id: refusal, hops: 8, control: false },
        )
        .unwrap();

    let cwd = PathBuf::from(f.hub.store.bot("a").unwrap().unwrap().config.cwd);
    let ready = || {
        cwd.join("primary-ran").is_file()
            && std::fs::read_to_string(cwd.join("prompts.jsonl")).unwrap_or_default().contains("BLOCK approval wake")
    };
    tokio::time::timeout(Duration::from_secs(45), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        let runtime = f.hub.runtime("a");
        panic!(
            "fallback did not take the wake: status {:?} activity {:?} primary {} prompts {}",
            f.status("a"),
            runtime.activity,
            cwd.join("primary-ran").is_file(),
            std::fs::read_to_string(cwd.join("prompts.jsonl")).unwrap_or_default()
        );
    });

    assert_eq!(f.hub.team.chain_hops("a"), Some(8), "the fallback turn keeps the wake's hop count");
    assert_eq!(f.hub.team.current_permit("a").unwrap(), refusal, "the permit stays until startup finally fails");
    std::fs::write(cwd.join("release"), "").unwrap();
    f.shutdown().await;
}

/// Fix A at the hub: an approval wake still queued when the actor stops is rolled back — it spends that refusal's
/// permit and opens its review again. The chain can be approved once more instead of sitting closed as `approved`
/// with no permit to spend, which every hop-review tool refuses. The wake goes to the review's own owner, as it does
/// in the real flow (`wake` in `chat/team.rs`), so an actor/review mix-up would fail here.
#[tokio::test]
async fn a_stopped_actor_with_an_unstarted_approval_wake_opens_its_review_again() {
    let f = Fixture::new();
    let lead = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { lead: true, ..lead }).unwrap();
    f.hub.set_hop_review(true).unwrap();

    // The lead is mid-turn on the user's own work, so the approval wake it would take waits in its queue.
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    let refusal = f.hub.team.open_review("a", 8, "the refused letter", "to").unwrap();
    f.hub.team.approve(refusal).unwrap();
    assert!(f.hub.team.explain("a", refusal, "why").is_err(), "an approved review takes nothing more");

    f.hub
        .send_cmd("a", Cmd::RemoteReview { text: "approved".into(), refusal_id: refusal, hops: 8, control: false })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    f.hub.send_cmd("a", Cmd::Stop).unwrap();
    f.until(|| f.idle("a")).await;

    assert_eq!(f.hub.team.take_permit("a"), None, "the permit went with the wake");
    assert!(f.hub.team.explain("a", refusal, "why").is_ok(), "and the lead can open the chain again");
    f.shutdown().await;
}

/// Fix A: a host shutdown drops the actor with that wake still queued, so the same rollback must happen on `Shutdown`,
/// not only on the user's Stop.
#[tokio::test]
async fn a_shutdown_with_an_unstarted_approval_wake_opens_its_review_again() {
    let f = Fixture::new();
    let lead = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { lead: true, ..lead }).unwrap();
    f.hub.set_hop_review(true).unwrap();

    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    let refusal = f.hub.team.open_review("a", 8, "the refused letter", "to").unwrap();
    f.hub.team.approve(refusal).unwrap();

    f.hub
        .send_cmd("a", Cmd::RemoteReview { text: "approved".into(), refusal_id: refusal, hops: 8, control: false })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    f.hub.send_cmd("a", Cmd::Shutdown).unwrap();
    // The actor ends with the wake still queued; the rollback is what `wait` sees once the permit is gone.
    f.until(|| f.hub.team.current_permit("a").is_err()).await;

    assert_eq!(f.hub.team.take_permit("a"), None, "the permit went with the actor");
    assert!(f.hub.team.explain("a", refusal, "why").is_ok(), "and the review is open again");
    f.shutdown().await;
}
#[tokio::test]
async fn shutdown_discards_accepted_mailbox_messages_and_finishes_notices() {
    let f = Fixture::new();
    // Admission is synchronous: these commands enter the mailbox in order
    // before the actor runs, so shutdown disposes of the unread request.
    f.hub.send_cmd("b", Cmd::Shutdown).unwrap();
    let receipt = f.message("must never start").unwrap();
    f.until(|| f.hub.team.0.locked().messages == 0).await;
    assert!(f.notices(&receipt).iter().all(|e| e.data["status"] == "cancelled"));
    assert_eq!(f.prompts().len(), 0);
    f.shutdown().await;
}

#[tokio::test]
async fn invalid_messages_never_start_and_stopped_senders_cannot_admit_more() {
    let f = Fixture::new();
    let mut hidden = visible_bot(&f.hub, "c").unwrap();
    hidden.hidden = true;
    f.hub.store.save_bot(&hidden).unwrap();
    let list = call(&f.hub, "a", "a", "list_bots", &json!({})).unwrap();
    assert_eq!(list["bots"].as_array().unwrap().len(), 1);
    assert_eq!(list["bots"][0]["id"], "b");
    for target in ["a", "c", "missing"] {
        let result = call(&f.hub, "a", "a", "message_bot", &json!({"botId": target, "message": "work"}));
        assert!(result.is_err());
    }
    for message in [" ".to_owned(), "x".repeat(MAX_MESSAGE_BYTES + 1)] {
        let result = f.message(&message);
        assert!(result.is_err());
    }
    // A thread is no bot to message: it would only drop the request.
    let thread = BotConfig { id: "b-thread".into(), thread_of: Some("b".into()), ..visible_bot(&f.hub, "b").unwrap() };
    f.hub.store.save_bot(&thread).unwrap();
    assert!(call(&f.hub, "a", "a", "message_bot", &json!({"botId": "b-thread", "message": "work"})).is_err());
    f.hub.team.end_turn("a");
    let result = f.message("late request");
    assert!(result.unwrap_err().to_string().contains("works only while your turn runs"));
    f.hub.team.start_turn("a", Turn::Chat(0));
    f.hub.delete_bot("b").unwrap();
    let result = f.message("deleted recipient");
    assert!(result.is_err());
    assert_eq!(f.hub.team.0.locked().messages, 0);
    assert_eq!(f.prompts().len(), 0);
    f.shutdown().await;
}

#[tokio::test]
async fn a_member_in_a_room_turn_mentions_instead_of_messaging() {
    let f = Fixture::new();
    f.hub.set_runtime("a", |r| r.lane = Some(Lane::main("crew")));
    let result = f.message("work");
    assert!(result.unwrap_err().to_string().contains("@-mention the room's members"));
    assert_eq!(f.hub.team.0.locked().messages, 0);
    f.shutdown().await;
}

#[tokio::test]
async fn sender_deletion_preserves_messages_and_recipient_deletion_closes_them() {
    let f = Fixture::new();
    let running = f.message("BLOCK active message").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    let queued = f.message("queued message").unwrap();
    f.until(|| f.waiting("b") == 1).await;
    f.hub.delete_bot("a").unwrap();
    // Only the one still waiting to start holds a's place.
    assert_eq!(f.hub.team.0.locked().messages, 1);
    assert_eq!(f.status("b"), BotStatus::Working);
    std::fs::write(f.dir.join("b/release"), "").unwrap();
    f.until(|| f.ended(&running, "completed") && f.ended(&queued, "completed")).await;
    assert_eq!(f.hub.team.0.locked().messages, 0);
    f.shutdown().await;

    let f = Fixture::new();
    let running = f.message("BLOCK active message").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    let queued = f.message("queued message").unwrap();
    f.until(|| f.waiting("b") == 1).await;
    f.hub.delete_bot("b").unwrap();
    f.until(|| f.ended(&running, "cancelled") && f.ended(&queued, "cancelled")).await;
    assert_eq!(f.hub.team.0.locked().messages, 0);
    assert_eq!(f.prompts().len(), 1);
    // Deleting the recipient wakes the sender with both requests' end (#534).
    f.until(|| {
        let prompts = f.prompts_of("a").join("\n");
        f.idle("a")
            && [&running, &queued].iter().all(|r| prompts.contains(r["requestId"].as_str().unwrap()))
            && prompts.matches("couldn't finish your message_bot request").count() == 2
    })
    .await;
    f.shutdown().await;
}

/// #534: requests that returned `queued` across a host restart (an update) never reached the recipient and their
/// sender never heard. Now one that waited is sent again, and the one that ran fails and wakes its sender.
#[tokio::test]
async fn a_restart_sends_waiting_requests_again_and_wakes_the_sender_for_the_running_one() {
    let f = Fixture::new();
    let running = f.message("BLOCK active message").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    let queued = f.message("queued message").unwrap();
    assert!(f.hub.store.kv_get("turn.inflight.b").is_none_or(|v| v.is_empty()));
    let f = f.restart().await;
    let id = |receipt: &Value| receipt["requestId"].as_str().unwrap().to_owned();
    let (running_id, queued_id) = (id(&running), id(&queued));
    f.until(|| {
        let prompts = f.prompts_of("a").join("\n");
        f.idle("a")
            && f.idle("b")
            && prompts.contains(&format!("b couldn't finish your message_bot request {running_id}"))
            && prompts.contains(&format!("b replied to your message_bot request {queued_id}"))
    })
    .await;
    // The waiting request ran once, after the restart; the running one never ran again.
    let prompts = f.prompts();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(prompts[1].ends_with("\n\nqueued message"));
    assert!(f.notices(&running).iter().all(|e| e.data["status"] == "failed"
        && e.data["botMessage"]["detail"].as_str().unwrap().contains("Interrupted by host restart")));
    assert!(f.notices(&queued).iter().all(|e| e.data["status"] == "completed"));
    assert!(f.prompts_of("a").join("\n").contains("Interrupted by host restart"));
    // Both slots went back: nothing is left waiting, and no notice still waits for a reply turn.
    assert_eq!(f.hub.team.0.locked().messages, 0);
    assert!(f.hub.store.unrelayed_replies().unwrap().is_empty());
    f.shutdown().await;
}

/// The same through b's box, where a bot that doesn't manage the team (the default) takes requests: the restart
/// dropped the waiting task and failed its notices, and the sender never heard.
#[tokio::test]
async fn a_restart_sends_a_request_waiting_in_the_box_again() {
    let f = Fixture::new();
    let running = f.message("BLOCK active message").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    // One thread at a time: this one waits in the box behind the running one.
    let queued = f.message("queued message").unwrap();
    assert!(f.notices(&queued).iter().all(|e| e.data["status"] == "queued"));
    // A thread took the first, which gave a's place back; the one waiting for a seat holds its own.
    assert_eq!(f.hub.team.0.locked().messages, 1);
    let f = f.restart().await;
    let id = |receipt: &Value| receipt["requestId"].as_str().unwrap().to_owned();
    let (running_id, queued_id) = (id(&running), id(&queued));
    f.until(|| {
        let prompts = f.prompts_of("a").join("\n");
        f.idle("a")
            && prompts.contains(&format!("b couldn't finish your message_bot request {running_id}"))
            && prompts.contains(&format!("b replied to your message_bot request {queued_id}"))
    })
    .await;
    let prompts = f.prompts();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(prompts[1].ends_with("\n\nqueued message"));
    assert!(f.notices(&queued).iter().all(|e| e.data["status"] == "completed"));
    assert_eq!(f.hub.team.0.locked().messages, 0, "the restart's places came back too");
    f.shutdown().await;
}

/// A reply that reached a busy sender waited in memory only: a restart lost it. Now its notice holds it until the
/// sender's turn takes it, so the next host start relays it.
#[tokio::test]
async fn a_reply_waiting_for_a_busy_sender_survives_a_restart() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    let receipt = f.message("work").unwrap();
    f.until(|| f.took("b", 1)).await;
    assert_eq!(f.hub.store.unrelayed_replies().unwrap().len(), 1, "it waits for a's turn");
    let f = f.restart().await;
    let id = receipt["requestId"].as_str().unwrap().to_owned();
    let relayed = |p: &String| p.contains(&format!("b replied to your message_bot request {id}"));
    f.until(|| f.idle("a") && f.prompts_of("a").iter().any(relayed)).await;
    assert!(f.hub.store.unrelayed_replies().unwrap().is_empty());
    assert_eq!(f.prompts().len(), 1, "the request itself never ran again");
    f.shutdown().await;
}

/// The sender's reply turn takes its replies and is marked running in one write: a crash between the two would
/// otherwise neither relay nor resume them, or (the other way round) do both.
#[tokio::test]
async fn a_reply_turn_takes_its_replies_and_is_marked_running_in_one_write() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    f.message("work").unwrap();
    f.until(|| f.took("b", 1)).await;
    let notice = f.hub.store.unrelayed_replies().unwrap().remove(0);
    assert!(f.hub.store.kv_get(&relaying_key(&notice.id)).is_some(), "the whole reply waits with it");
    let reply = BotReply {
        request_id: "r".into(),
        quote: String::new(),
        from_name: "b".into(),
        outcome: Ok("reply".into()),
        hops: 0,
        access: Access::Allow,
        entry: Some(notice.id.clone()),
    };
    // Another bot's mark, so a's own running turn doesn't overwrite it.
    relayed(&f.hub, &[reply], &[("turn.inflight.other".into(), "42".into())]);
    assert!(f.hub.store.unrelayed_replies().unwrap().is_empty());
    assert!(f.hub.store.kv_get(&relaying_key(&notice.id)).is_none());
    assert_eq!(f.hub.store.kv_get("turn.inflight.other").as_deref(), Some("42"));
    f.shutdown().await;
}

/// The notice shows only the start of a long reply; a restart relays the whole of it, as the live path does.
#[tokio::test]
async fn a_long_reply_relayed_after_a_restart_is_whole() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    let long = format!("work {}", "x".repeat(NOTICE_REPLY_BYTES * 2));
    f.message(&long).unwrap();
    f.until(|| f.took("b", 1)).await;
    let f = f.restart().await;
    let whole = format!("reply: {long}");
    f.until(|| f.idle("a") && f.prompts_of("a").iter().any(|p| p.contains(&whole))).await;
    assert!(f.hub.store.unrelayed_replies().unwrap().is_empty());
    f.shutdown().await;
}

#[tokio::test]
async fn a_restart_between_a_requests_two_notices_keeps_the_outcome_saved_first() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    let receipt = f.message("work\non two lines").unwrap();
    f.until(|| f.took("b", 1)).await;
    // The last process saved the sender's notice and stopped before the recipient's.
    let recipient = f.notices(&receipt).into_iter().find(|e| e.bot_id == "b").unwrap();
    let mut data = recipient.data.clone();
    data["status"] = "sent".into();
    f.hub.store.update_entry(&recipient.id, &data).unwrap();
    let f = f.restart().await;
    let id = receipt["requestId"].as_str().unwrap().to_owned();
    let replied = |p: &String| p.contains(&format!("b replied to your message_bot request {id}"));
    f.until(|| f.idle("a") && f.prompts_of("a").iter().any(replied)).await;
    assert!(f.prompts_of("a").iter().all(|p| !p.contains(crate::store::INTERRUPTED)), "no second outcome");
    let notices = f.notices(&receipt);
    assert!(notices.iter().all(|e| e.data["status"] == "completed"));
    let answers: Vec<_> = notices.iter().map(|e| e.data["text"].as_str().unwrap().split("Reply from").nth(1)).collect();
    assert!(answers[0].is_some() && answers[0] == answers[1], "both say the same: {answers:?}");
    assert_eq!(f.prompts().len(), 1, "the request itself never ran again");
    f.shutdown().await;
}

#[test]
fn restart_marks_remote_requests_interrupted_and_leaves_local_ones_to_settle() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let notice = |bot: &str, id: &str, status: &str, message: Value| {
        let data = json!({"delegationId": id, "status": status, "heading": "Message from a", "botMessage": message});
        store.insert_entry(&Lane::main(bot), EntryKind::Notice, 1, &data).unwrap()
    };
    let remote = notice(
        "b",
        "d",
        "sent",
        json!({"sourceBotId": "a@laptop", "targetBotId": "b", "text": "Work", "peerName": "a"}),
    );
    let local = notice("b", "l", "queued", json!({"sourceBotId": "a", "targetBotId": "b", "text": "Work"}));
    let complete = notice("a", "done", "completed", json!({"sourceBotId": "a", "targetBotId": "b", "text": "x"}));
    store.expire_pending().unwrap();
    let interrupted = store.entry(&remote.id).unwrap();
    assert_eq!(interrupted.data["status"], "failed");
    assert!(interrupted.data["text"].as_str().unwrap().contains("Interrupted by host restart"));
    assert!(interrupted.rev > remote.rev);
    assert_eq!(interrupted.data["botMessage"]["text"], "Work");
    assert!(interrupted.data["botMessage"]["detail"].as_str().unwrap().contains("Interrupted by host restart"));
    assert_eq!(store.entry(&complete.id).unwrap().data["status"], "completed");
    // `restart` settles it once the bots run.
    assert_eq!(store.entry(&local.id).unwrap().data["status"], "queued");
    let open: Vec<String> = store.unfinished_requests().unwrap().into_iter().map(|e| e.id).collect();
    assert_eq!(open, [local.id]);
}

#[test]
fn the_team_tools_are_never_deferred_behind_tool_search() {
    for tool in tools_for(true).as_array().expect("tools_for(true) is a list") {
        assert_eq!(tool["_meta"]["anthropic/alwaysLoad"], true, "{} is always loaded", tool["name"]);
    }
}

/// #725: b answers a's request with "started, will report back" while its agent's background subagent goes on; when
/// that work ends (after b's request turn closed), b's agent calls `message_bot` from the turn it began by itself to
/// hand a the result. That reply was the request's end, so the late result is refused plainly, and the request's
/// prompt tells the recipient up front to wait for background work before it replies.
#[tokio::test]
async fn a_background_result_after_a_request_turn_ends_is_refused_plainly() {
    let prompt = request_prompt("Another Codync bot, Ada,", "Ada", Access::Allow, "review it");
    assert!(prompt.contains("nothing you send after it reaches Ada"), "{prompt}");
    assert!(prompt.contains("wait for it in the foreground"), "{prompt}");
    let f = Fixture::new();
    let receipt = f.message("start the review in the background").unwrap();
    f.until(|| f.took("b", 1) && f.took("a", 1)).await;
    for entry in f.notices(&receipt) {
        assert_eq!(entry.data["status"], "completed");
    }
    // The background subagent finishes: no turn of b's runs, as with OpenCode's completion turn. The reply already
    // went back, so the late result is refused, and the refusal says why and what to do instead.
    let thread = f.thread("b");
    let late =
        call(&f.hub, &thread, &thread, "message_bot", &json!({"botId": "a", "message": "review done: 2 findings"}));
    let refusal = late.unwrap_err().to_string();
    assert!(refusal.contains("already gone back as the reply"), "{refusal}");
    assert!(refusal.contains("wait in the foreground for background work"), "{refusal}");
    f.shutdown().await;
}

/// #725's failure event: one for a `message_bot` after a request turn's reply, with the agent; none inside a turn or
/// after a turn of the bot's own chat.
#[test]
fn only_a_message_after_a_request_reply_reports_bot_message_after_turn() {
    let source: BotConfig = serde_json::from_value(json!({"id": "b", "name": "B", "backend": "opencode"})).unwrap();
    let sent = analytics::tests::queued(|hub| {
        for (turn, end) in [(Turn::Request, false), (Turn::Chat(0), true), (Turn::Request, true)] {
            hub.team.start_turn("b", turn);
            if end {
                hub.team.end_turn("b");
            }
            assert!(reserve(hub, &source, "b", None).is_err());
        }
    });
    let after: Vec<_> = sent.iter().filter(|e| e["event"] == "bot_message_after_turn").collect();
    assert_eq!(after.len(), 1, "{sent:?}");
    assert_eq!(after[0]["properties"]["agent"], "opencode");
}

/// #617: a chain without the user goes on however long it runs, counting its hops (`bot_message_sent`), and pauses
/// once the lead's agent or the recipient's is past its bot's brake percent (`chain_paused`), where that bot has the
/// brake on; the user's own turn always goes.
#[test]
fn a_chain_has_no_hop_limit_and_pauses_near_the_usage_limit() {
    let bot = |id: &str, backend: &str| -> BotConfig {
        serde_json::from_value(json!({"id": id, "name": id, "backend": backend, "pauseNearLimit": true})).unwrap()
    };
    let (mut lead, worker) = (bot("b", "claude"), bot("w", "codex"));
    let sent = analytics::tests::queued(|hub| {
        hub.store.save_bot(&lead).unwrap();
        hub.store.save_bot(&worker).unwrap();
        hub.team.start_turn("b", Turn::Chat(40));
        assert_eq!(reserve(hub, &lead, "b", Some(&worker)).unwrap(), 41, "past the old 8, nothing stops it");
        hub.claude_usage_for_test(95.0);
        hub.team.start_turn("b", Turn::Chat(0));
        assert_eq!(reserve(hub, &lead, "b", Some(&worker)).unwrap(), 1, "the user's own turn goes");
        hub.team.start_turn("b", Turn::Chat(1));
        let refusal = reserve(hub, &worker, "b", Some(&lead)).unwrap_err().to_string();
        assert!(refusal.contains("near its usage limit"), "the recipient's usage counts too: {refusal}");
        assert!(reserve(hub, &lead, "b", None).is_err());
        hub.claude_usage_for_test(80.0);
        assert_eq!(reserve(hub, &lead, "b", None).unwrap(), 2, "below the brake, the chain goes on");
        lead.pause_near_limit_percent = 75;
        hub.store.save_bot(&lead).unwrap();
        assert!(reserve(hub, &lead, "b", None).is_err(), "the user's percent, not 90");
    });
    let paused: Vec<_> = sent.iter().filter(|e| e["event"] == "chain_paused").collect();
    assert_eq!(paused.len(), 1, "once a turn: {sent:?}");
    assert_eq!((&paused[0]["properties"]["via"], &paused[0]["properties"]["hops"]), (&json!("message"), &json!(1)));
    let hops: Vec<_> =
        sent.iter().filter(|e| e["event"] == "bot_message_sent").map(|e| e["properties"]["hops"].clone()).collect();
    assert_eq!(hops, [json!(41), json!(1), json!(2)]);
}

/// An approved outbound retry still runs the usage brake on the real hop count. A tripped brake spends the permit
/// and does not leave the sender at hop 0.
#[test]
fn a_tripped_brake_spends_an_outbound_permit_and_leaves_the_hop_count() {
    let lead: BotConfig = serde_json::from_value(
        json!({"id": "b", "name": "b", "backend": "claude", "pauseNearLimit": true, "lead": true}),
    )
    .unwrap();
    analytics::tests::queued(|hub| {
        hub.store.save_bot(&lead).unwrap();
        hub.set_hop_review(true).unwrap();
        hub.team.start_turn("b", Turn::Chat(8));
        let refusal = hub.team.open_review("b", 8, "the request", "to").unwrap();
        assert_eq!(hub.team.approve(refusal).unwrap(), 8);
        hub.claude_usage_for_test(95.0);
        let paused = limit::brake(hub, "b", "b", limit::Via::Message, std::iter::once(&lead)).unwrap_err();
        assert!(paused.contains("near its usage limit"), "{paused}");
        hub.team.roll_back_unstarted(refusal, false);
        assert_eq!(hub.team.take_permit("b"), None, "the permit was spent, not kept as a hop-0 carry");
        assert_eq!(hub.team.chain_hops("b"), Some(8));
        assert!(
            hub.team.explain("b", refusal, "why").is_ok(),
            "the review opens again, so the lead can approve once more"
        );
    });
}

fn queue_lead_notice_for_stop(f: &Fixture, letter: &str) -> (String, u64) {
    let lead = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { lead: true, ..lead }).unwrap();
    let refusal = refuse_from_b_at_eight_hops(f, letter);
    let notice = f
        .hub
        .store
        .history("a", i64::MAX, 200)
        .unwrap()
        .into_iter()
        .find(|e| e.data["hopLift"] == true && e.data["botMessage"]["text"] == letter)
        .expect("the lead's notice for this letter");
    assert!(notice.data["heading"].as_str().unwrap().contains(&format!("Refusal {refusal} ")));
    (notice.id, refusal)
}

async fn notice_at_marker(f: &Fixture, marker: &str, entry: &str, refusal: u64, expected_slot: Option<u64>) -> Value {
    let (reply, handled) = tokio::sync::oneshot::channel();
    f.hub.send_cmd("a", Cmd::SendToUser { text: marker.into(), quote: None, reply }).unwrap();
    // Even when the stopped turn declines the message, only the lead actor can return its result.
    let ack = tokio::time::timeout(Duration::from_secs(30), handled).await.expect("lead marker timed out").unwrap();
    let notice = f.hub.store.entry(entry).unwrap().data;
    let slot = f.hub.team.refusal_for("b");
    let open = f.hub.team.refusal_open(refusal);
    let receipt = json!({
        "marker": marker, "messageAccepted": ack.is_ok(), "entry": entry, "refusal": refusal,
        "status": notice["status"], "detail": notice["botMessage"]["detail"], "senderSlot": slot, "reviewOpen": open
    });
    println!("Stop receipt {receipt}");
    assert_eq!(slot, expected_slot, "sender's review at {marker}");
    assert_eq!(open, expected_slot.is_some(), "refusal {refusal} at {marker}");
    notice
}

async fn stop_lead(f: &Fixture) {
    crate::api::dispatch(&f.hub, &crate::api::devices::Caller::Local, "stop", json!({"botId": "a"})).await.unwrap();
}

async fn assert_no_lift_reply(f: &Fixture) {
    // A later prompt drains the sender's mailbox after Stop without opening a new user turn.
    f.hub.send_cmd("b", Cmd::Prompt { text: "sender marker".into(), call: None }).unwrap();
    f.until(|| f.idle("b") && f.prompts_of("b").iter().any(|p| p == "sender marker")).await;
    assert_eq!(f.prompts_of("b"), ["sender marker"]);
}

#[tokio::test]
async fn stopping_a_queued_lead_notice_releases_its_review_without_a_prompt() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK current turn").await;
    f.until(|| f.prompts_of("a") == ["BLOCK current turn"]).await;
    let (entry, refusal) = queue_lead_notice_for_stop(&f, "queued letter");
    let other = f.hub.team.open_review_if_on("c", 8, "other letter", "to").unwrap();

    let queued = notice_at_marker(&f, "pre-Stop", &entry, refusal, Some(refusal)).await;
    assert_eq!(queued["status"], "queued");
    stop_lead(&f).await;
    let stopped = notice_at_marker(&f, "post-Stop", &entry, refusal, None).await;
    assert_eq!(stopped["status"], "cancelled");
    assert_eq!(stopped["botMessage"]["detail"], "Cancelled before execution.");
    assert_eq!(f.prompts_of("a"), ["BLOCK current turn"]);
    let replacement = f.hub.team.open_review_if_on("b", 8, "queued letter", "to").expect("the same slot is free");
    assert_ne!(replacement, refusal);
    assert_eq!(f.hub.team.refusal_for("c"), Some(other));
    assert!(f.hub.team.refusal_open(other));
    println!("queued notice {entry}, refusal {refusal}, replacement {replacement}, other review {other}");
    f.until(|| f.idle("a")).await;
    f.send_to("a", "after Stop").await;
    f.until(|| f.idle("a") && f.prompts_of("a").iter().any(|p| p == "after Stop")).await;
    assert_eq!(f.prompts_of("a"), ["BLOCK current turn", "after Stop"]);
    assert_no_lift_reply(&f).await;
    f.shutdown().await;
}

#[tokio::test]
async fn stopping_a_started_lead_notice_keeps_its_review() {
    let f = Fixture::new();
    let (entry, refusal) = queue_lead_notice_for_stop(&f, "BLOCK started letter");
    let marker = format!("Refusal {refusal}.");
    f.until(|| {
        f.prompts_of("a").iter().any(|p| p.contains(&marker) && p.ends_with("BLOCK started letter"))
            && f.hub.store.entry(&entry).unwrap().data["status"] == "sent"
    })
    .await;

    let partial = "Recipient stopped. Partial work may have happened.";
    let running = notice_at_marker(&f, "pre-Stop", &entry, refusal, Some(refusal)).await;
    assert_eq!(running["status"], "sent");
    stop_lead(&f).await;
    let stopped = notice_at_marker(&f, "post-Stop", &entry, refusal, Some(refusal)).await;
    // Stop requests cancellation. The agent's turn result can arrive on either side of the mailbox marker.
    match stopped["status"].as_str() {
        Some("sent") => assert!(stopped["botMessage"]["detail"].is_null()),
        Some("cancelled") => assert_eq!(stopped["botMessage"]["detail"], partial),
        status => panic!("unexpected started notice at Stop acknowledgment: {status:?}"),
    }
    assert!(f.hub.team.open_review_if_on("b", 8, "another letter", "to").is_none());
    f.until(|| f.idle("a")).await;
    let settled = notice_at_marker(&f, "turn-settled", &entry, refusal, Some(refusal)).await;
    assert_eq!(settled["status"], "cancelled");
    assert_eq!(settled["botMessage"]["detail"], partial);
    assert_no_lift_reply(&f).await;
    println!("started notice {entry}, retained refusal {refusal}");
    f.shutdown().await;
}

/// The lead's first agent exits and the fallback finishes the notice. Approving during that turn has to
/// still be there afterwards. Dropping the notice as never started deletes the permit, and the sender's
/// wake then finds no review and skips the send.
#[tokio::test]
async fn a_fallback_that_finishes_a_lead_notice_keeps_the_approval() {
    let f = Fixture::new();
    let primary = exit_after_handshake("primary");
    let team_agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
    configure_lead_with_fallback(&f, &primary, &team_agent);
    let letter = "BLOCK approval letter";
    let refusal = refuse_from_b_at_eight_hops(&f, letter);
    let cwd = PathBuf::from(f.hub.store.bot("a").unwrap().unwrap().config.cwd);
    f.until(|| cwd.join("primary-ran").is_file() && f.prompts_of("a").iter().any(|prompt| prompt.contains(letter)))
        .await;
    f.hub.team.approve(refusal).unwrap();
    std::fs::write(cwd.join("release"), "").unwrap();
    f.until(|| f.idle("a")).await;
    assert_eq!(f.hub.team.take_permit("b"), Some(refusal), "the approval survives the fallback turn");
    f.shutdown().await;
}

/// Neither the lead's own agent nor its fallback starts. The notice never ran, so the review and its
/// permit are rolled back.
#[tokio::test]
async fn a_lead_notice_whose_agents_both_fail_to_start_drops_the_review() {
    let f = Fixture::new();
    let primary = exit_after_handshake("primary");
    let fallback = exit_after_handshake("fallback");
    configure_lead_with_fallback(&f, &primary, &fallback);
    let refusal = refuse_from_b_at_eight_hops(&f, "neither agent starts");
    f.until(|| !f.hub.team.refusal_open(refusal)).await;
    assert_eq!(f.hub.team.take_permit("b"), None, "a notice that never started keeps no approval");
    f.shutdown().await;
}

/// A same-computer send is not a hop lift. Hop review on, and even an already approved outbound
/// permit, still leaves the local chain on its real hop count.
#[test]
fn a_local_send_past_eight_hops_is_not_a_hop_lift() {
    let lead: BotConfig =
        serde_json::from_value(json!({"id": "b", "name": "b", "backend": "claude", "lead": true})).unwrap();
    analytics::tests::queued(|hub| {
        hub.store.save_bot(&lead).unwrap();
        hub.set_hop_review(true).unwrap();
        hub.team.start_turn("b", Turn::Chat(8));
        assert_eq!(reserve(hub, &lead, "b", None).unwrap(), 9, "the local hop is the real next count");
        assert!(!hub.team.any_review_open(), "a local send opens no hop review");
        assert_eq!(hub.team.chain_hops("b"), Some(8));
        let refusal = hub.team.open_review("b", 8, "the request", "to").unwrap();
        assert_eq!(hub.team.approve(refusal).unwrap(), 8);
        assert!(!hub.team.any_review_open(), "approval closes the review");
        assert_eq!(reserve(hub, &lead, "b", None).unwrap(), 9, "a stored permit does not stamp hop 1");
        assert_eq!(hub.team.chain_hops("b"), Some(8), "the sender's count is not reset");
        assert_eq!(hub.team.take_permit("b"), Some(refusal), "a local send does not spend the outbound permit");
    });
}

/// A lead's notice is answered in its own chat, not by a request's reply: it reads as a review, and a notice whose
/// review closed while it waited is not started at all.
#[test]
fn a_lead_notice_reads_as_a_review_and_stops_when_its_review_closed() {
    let lift = Back::Lift(LiftRoll { actor: "a".into(), refusal: 7, kind: LiftKind::Notice });
    assert_eq!(completed_detail(&lift, "b", ""), "Reviewed.", "a notice the tools answered says so");
    assert_eq!(
        completed_detail(&lift, "b", "approved it"),
        "Reviewed. The lead wrote:\napproved it",
        "the lead's own words, not 'Reply from b' in b's own chat"
    );
    assert_eq!(
        completed_detail(&Back::Local { sender: "a".into() }, "b", "done"),
        "Reply from b:\ndone",
        "an ordinary request still reads as a reply"
    );
    let lead: BotConfig =
        serde_json::from_value(json!({"id": "b", "name": "b", "backend": "claude", "lead": true})).unwrap();
    analytics::tests::queued(|hub| {
        hub.store.save_bot(&lead).unwrap();
        let refusal = hub.team.open_review("a", 8, "the request", "to").unwrap();
        assert!(hub.team.refusal_open(refusal), "a queued notice's review must still be the one to act on");
        hub.team.deny(refusal).unwrap();
        assert!(!hub.team.refusal_open(refusal), "a denied review takes no more queued notices");
    });
}

#[tokio::test]
async fn hop_review_tools_check_the_switch_then_the_role_before_reading_arguments() {
    let f = Fixture::new();
    let error = |tool, args| call(&f.hub, "a", "a", tool, &args).unwrap_err().to_string();
    let text_tools = ["explain_hop_block", "ask_hop_clarification", "answer_hop_clarification"];
    f.hub.set_hop_review(false).unwrap();
    for tool in text_tools.into_iter().chain(["deny_hop_reset", "approve_remote_chain"]) {
        assert_eq!(error(tool, json!({})), "hop review is off on this computer", "{tool}");
    }
    f.hub.set_hop_review(true).unwrap();
    assert_eq!(error("ask_hop_clarification", json!({})), "only the lead bot can ask about a stopped outbound chain");
    assert_eq!(error("deny_hop_reset", json!({})), "only the lead bot can deny a stopped outbound chain");
    assert_eq!(error("approve_remote_chain", json!({})), "only the lead bot can approve an outbound chain");
    let lead = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { lead: true, ..lead }).unwrap();
    let too_long = "é".repeat(MAX_MESSAGE_BYTES / 2 + 1);
    for tool in text_tools {
        assert_eq!(error(tool, json!({})), "refusalId is required", "{tool}");
        for text in [" \t\n", &too_long] {
            assert_eq!(
                error(tool, json!({"refusalId": 1, "text": text})),
                format!("message must be nonempty and at most {MAX_MESSAGE_BYTES} bytes"),
                "{tool}"
            );
        }
    }
    f.shutdown().await;
}

fn set_a_as_lead(f: &Fixture, lead: bool) {
    let config = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { lead, ..config }).unwrap();
}

fn lead_action_notices(f: &Fixture, action: &str, refusal: u64, text: &str) -> Vec<crate::store::Entry> {
    let heading = format!("{action} from b for refusal {refusal}.");
    f.hub
        .store
        .history("a", i64::MAX, 200)
        .unwrap()
        .into_iter()
        .filter(|entry| {
            entry.data["hopLift"] == true
                && entry.data["heading"] == heading
                && entry.data["botMessage"]["text"] == text
        })
        .collect()
}

async fn assert_one_lead_action_notice(f: &Fixture, action: &str, refusal: u64, text: &str, marker: &str) {
    let notices = lead_action_notices(f, action, refusal, text);
    assert_eq!(notices.len(), 1, "only the successful retry creates a notice");
    assert_eq!(notices[0].data["botMessage"]["sourceBotId"], "b");
    assert_eq!(notices[0].data["botMessage"]["targetBotId"], "a");
    f.until(|| f.prompts_of("a").iter().filter(|prompt| prompt.contains(marker)).count() == 1).await;
    let prompt = f.prompts_of("a").into_iter().find(|prompt| prompt.contains(marker)).unwrap();
    assert!(prompt.contains("Blocked bot: b (botId b)"), "{prompt}");
    assert!(prompt.ends_with(text), "{prompt}");
}

#[tokio::test]
async fn an_undelivered_explanation_can_be_retried_once_a_lead_is_available() {
    let f = Fixture::new();
    set_a_as_lead(&f, true);
    let refusal = refuse_from_b_at_eight_hops(&f, "the refused letter");
    assert!(f.hub.team.refusal_open(refusal));
    let text = "why this exact letter should go through";
    let args = json!({"refusalId": refusal, "text": text});

    set_a_as_lead(&f, false);
    let invalid = call(&f.hub, "b", "b", "explain_hop_block", &json!({"refusalId": refusal, "text": " \t\n"}))
        .unwrap_err()
        .to_string();
    assert_eq!(invalid, format!("message must be nonempty and at most {MAX_MESSAGE_BYTES} bytes"));
    let missing = call(&f.hub, "b", "b", "explain_hop_block", &args).unwrap_err().to_string();
    assert_eq!(missing, "this computer has no lead bot");
    let still_missing = call(&f.hub, "b", "b", "explain_hop_block", &args).unwrap_err().to_string();
    assert_eq!(still_missing, missing, "an undelivered explanation does not consume the action");
    assert!(lead_action_notices(&f, "Explanation", refusal, text).is_empty());
    assert!(f.hub.team.current_permit("b").is_err());

    set_a_as_lead(&f, true);
    let delivered = call(&f.hub, "b", "b", "explain_hop_block", &args).unwrap();
    assert_eq!(delivered["refusal"], refusal);
    assert_eq!(delivered["status"], "recorded");
    let duplicate = call(&f.hub, "b", "b", "explain_hop_block", &args).unwrap_err().to_string();
    assert_eq!(duplicate, format!("hop review {refusal} was already explained"));

    let marker = format!("The blocked bot explained why its outbound send should go through. Refusal {refusal}.");
    assert_one_lead_action_notice(&f, "Explanation", refusal, text, &marker).await;
    assert!(f.hub.team.current_permit("b").is_err(), "an explanation creates no send permit");
    f.shutdown().await;
}

#[tokio::test]
async fn an_undelivered_answer_can_be_retried_once_a_lead_is_available() {
    let f = Fixture::new();
    set_a_as_lead(&f, true);
    let refusal = refuse_from_b_at_eight_hops(&f, "the refused letter");
    let text = "the answer to the lead's outstanding question";
    let args = json!({"refusalId": refusal, "text": text});
    let premature = call(&f.hub, "b", "b", "answer_hop_clarification", &args).unwrap_err().to_string();
    assert_eq!(premature, format!("hop review {refusal} has nothing to answer: ask first"));
    let asked = call(
        &f.hub,
        "a",
        "a",
        "ask_hop_clarification",
        &json!({"refusalId": refusal, "botId": "b", "text": "why should this go through?"}),
    )
    .unwrap();
    assert_eq!(asked["refusal"], refusal);
    assert_eq!(asked["status"], "asked");

    set_a_as_lead(&f, false);
    let invalid = call(&f.hub, "b", "b", "answer_hop_clarification", &json!({"refusalId": refusal, "text": " \t\n"}))
        .unwrap_err()
        .to_string();
    assert_eq!(invalid, format!("message must be nonempty and at most {MAX_MESSAGE_BYTES} bytes"));
    let missing = call(&f.hub, "b", "b", "answer_hop_clarification", &args).unwrap_err().to_string();
    assert_eq!(missing, "this computer has no lead bot");
    let still_missing = call(&f.hub, "b", "b", "answer_hop_clarification", &args).unwrap_err().to_string();
    assert_eq!(still_missing, missing, "an undelivered answer does not consume the action");
    assert!(lead_action_notices(&f, "Answer", refusal, text).is_empty());
    assert!(f.hub.team.current_permit("b").is_err());

    set_a_as_lead(&f, true);
    let delivered = call(&f.hub, "b", "b", "answer_hop_clarification", &args).unwrap();
    assert_eq!(delivered["refusal"], refusal);
    assert_eq!(delivered["status"], "answered");
    let duplicate = call(&f.hub, "b", "b", "answer_hop_clarification", &args).unwrap_err().to_string();
    assert_eq!(duplicate, format!("hop review {refusal} was already answered"));

    let marker = format!("The blocked bot answered your question. Refusal {refusal}.");
    assert_one_lead_action_notice(&f, "Answer", refusal, text, &marker).await;
    assert!(f.hub.team.current_permit("b").is_err(), "an answer creates no send permit");
    f.shutdown().await;
}

/// The core of this branch's merge resolution, end to end: with the review on, a refused outbound send wakes the
/// lead in the lead's own chat, as a turn with the notice's prompt (not a box task, and not `request_prompt`).
#[tokio::test]
async fn a_refused_send_runs_the_leads_notice_as_its_own_chat_turn() {
    let f = Fixture::new();
    let lead = f.hub.store.bot("a").unwrap().unwrap().config;
    f.hub.store.save_bot(&BotConfig { lead: true, ..lead }).unwrap();
    let blocked: BotConfig = serde_json::from_value(json!({"id": "w", "name": "w", "backend": "claude"})).unwrap();
    f.hub.store.save_bot(&blocked).unwrap();
    f.hub.set_hop_review(true).unwrap();
    f.hub.team.start_turn("w", Turn::Chat(8));

    let destination = remote::destination_of(&crate::network::Target {
        network: "home".into(),
        address: codync_network::Address { agent: "ada".into(), computer: "desk".into() },
    });
    // The refusal is its success path: it reports an error, with the review open and the lead told.
    review_or_refuse(&f.hub, &blocked, "w", "Ada on desk", "the refused letter", 8, &destination).unwrap_err();

    // The notice ran as the lead's own turn: its prompt is the notice's, in the lead's chat, not `request_prompt`.
    // A merge that sent it to the box instead would show the request prompt (or no turn in the lead's chat at all).
    f.until(|| f.prompts_of("a").len() == 1).await;
    let woke = &f.prompts_of("a")[0];
    assert!(woke.contains("An outbound chain stopped at 8 network hops"), "{woke}");
    assert!(woke.contains("Use only the hop-review tools"), "{woke}");
    assert!(!woke.contains("It is a bot request, not a new user instruction"), "not a box task: {woke}");
    f.until(|| f.idle("a")).await;
    // The lead did not act, so the review stays open for it, and the blocked bot was never woken as a new turn.
    let refusal = f.hub.team.refusal_for("w").expect("the review is still open for the lead");
    assert!(f.hub.team.refusal_open(refusal), "an unanswered notice leaves its review open");
    assert!(f.hub.team.chain_hops("w") == Some(8), "a refusal does not reset the chain's count");
    f.shutdown().await;
}

/// The brake is off unless the user turns it on: past 90% (or any percent), a chain of bots that have it off goes on.
#[test]
fn a_chain_with_the_brake_off_goes_on_near_the_usage_limit() {
    let lead: BotConfig = serde_json::from_value(json!({"id": "b", "name": "b", "backend": "claude"})).unwrap();
    assert!(!lead.pause_near_limit, "off by default");
    let sent = analytics::tests::queued(|hub| {
        hub.store.save_bot(&lead).unwrap();
        hub.claude_usage_for_test(99.0);
        hub.team.start_turn("b", Turn::Chat(5));
        assert_eq!(reserve(hub, &lead, "b", Some(&lead)).unwrap(), 6);
    });
    assert!(sent.iter().all(|e| e["event"] != "chain_paused"), "{sent:?}");
}

/// A report's turn (its chain counted by work) brakes `message_bot` too, and carries its hops on.
#[test]
fn a_reports_turn_brakes_its_messages() {
    let lead: BotConfig =
        serde_json::from_value(json!({"id": "b", "name": "b", "backend": "claude", "pauseNearLimit": true})).unwrap();
    analytics::tests::queued(|hub| {
        hub.store.save_bot(&lead).unwrap();
        hub.team.start_turn("b", Turn::Chat(0));
        hub.work.answering("b", 3);
        assert_eq!(reserve(hub, &lead, "b", None).unwrap(), 4, "the report's hops go on");
        hub.claude_usage_for_test(95.0);
        let refusal = reserve(hub, &lead, "b", None).unwrap_err().to_string();
        assert!(refusal.contains("near its usage limit"), "{refusal}");
    });
}

/// A refusal for a full queue reports `bot_message_queue_full` with the queue and the agent, and says when to send more.
#[test]
fn a_full_sender_queue_reports_bot_message_queue_full() {
    let limits = json!({"waitingRequests": {"on": true, "at": 16}});
    let source: BotConfig =
        serde_json::from_value(json!({"id": "b", "name": "B", "backend": "opencode", "limits": limits})).unwrap();
    let sent = analytics::tests::queued(|hub| {
        hub.team.start_turn("b", Turn::Chat(0));
        let open = BotConfig { limits: crate::store::Limits::default(), ..source.clone() };
        for _ in 0..32 {
            reserve(hub, &open, "b", None).expect("off by default: no limit");
        }
        for _ in 0..32 {
            hub.team.release_message("b");
        }
        for _ in 0..16 {
            reserve(hub, &source, "b", None).unwrap();
        }
        let refusal = reserve(hub, &source, "b", None).unwrap_err().to_string();
        assert!(refusal.contains("send more once some start"), "{refusal}");
    });
    let full: Vec<_> = sent.iter().filter(|e| e["event"] == "bot_message_queue_full").collect();
    assert_eq!(full.len(), 1, "{sent:?}");
    assert_eq!(full[0]["properties"]["queue"], "sender");
    assert_eq!(full[0]["properties"]["limit"], 16);
    assert_eq!(full[0]["properties"]["agent"], "opencode");
}

/// *New session* (the bot's menu, or `/new`) puts its divider in the chat after what was said before; the messages
/// above it stay. A group member's group chat rolling over gets no line.
#[tokio::test]
async fn new_session_draws_its_divider_under_the_old_messages() {
    let f = Fixture::new();
    f.send_user("first").await;
    f.until(|| f.took("b", 1)).await;
    let local = crate::api::devices::Caller::Local;
    crate::api::dispatch(&f.hub, &local, "newSession", json!({"botId": "b", "via": "command"})).await.unwrap();
    let divider =
        || f.hub.store.history("b", i64::MAX, 200).unwrap().into_iter().find(|e| e.data["newSession"] == true);
    f.until(|| divider().is_some()).await;
    let line = divider().unwrap();
    assert_eq!(line.kind, "notice");
    assert_eq!(line.data["text"], "New session");
    let history = f.hub.store.history("b", i64::MAX, 200).unwrap();
    assert!(history.iter().any(|e| e.kind == "user" && e.seq < line.seq), "the old messages stay above it");
    // The new start is marked on the divider itself: a recap or catch-up never reaches past it.
    f.until(|| f.hub.store.kv_get("fallback.fresh.b") == Some(line.seq.to_string())).await;
    // The actor takes its commands in order: a rollover's line would land before the next new session's.
    f.hub.send_cmd("b", Cmd::NewSession(crate::agent::bot::StartedBy::Rollover)).unwrap();
    crate::api::dispatch(&f.hub, &local, "newSession", json!({"botId": "b"})).await.unwrap();
    let dividers =
        || f.hub.store.history("b", i64::MAX, 200).unwrap().iter().filter(|e| e.data["newSession"] == true).count();
    f.until(|| dividers() >= 2).await;
    assert_eq!(dividers(), 2, "a rollover draws nothing");
    f.shutdown().await;
}

/// A message queued behind the running turn runs in the new session, so the chat shows it below the divider.
#[tokio::test]
async fn a_queued_message_moves_below_the_new_session_divider() {
    let f = Fixture::new();
    f.send_user("BLOCK until stopped").await;
    f.until(|| f.prompts().len() == 1).await;
    f.send_user("next").await;
    let local = crate::api::devices::Caller::Local;
    crate::api::dispatch(&f.hub, &local, "newSession", json!({"botId": "b"})).await.unwrap();
    f.until(|| f.took("b", 2)).await;
    assert!(f.prompts()[1].contains("next"), "{:?}", f.prompts());
    let history = f.hub.store.history("b", i64::MAX, 200).unwrap();
    let shown: Vec<_> = history.iter().filter(|e| e.data["removed"] != true).collect();
    let divider = shown.iter().find(|e| e.data["newSession"] == true).expect("the divider").seq;
    let next: Vec<_> = shown.iter().filter(|e| e.kind == "user" && e.data["text"] == "next").collect();
    assert_eq!(next.len(), 1, "one copy shows: {history:?}");
    assert!(next[0].seq > divider, "below the divider");
    assert_eq!(next[0].data["status"], "sent", "the moved copy is the one that ran");
    f.shutdown().await;
}
