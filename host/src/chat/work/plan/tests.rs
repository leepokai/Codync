use super::*;
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::chat::calls::context::tests::{bot, hub};
use crate::chat::messages::{hand_on_queued, left_queued};
use crate::remote::identity::Identity;

#[test]
fn plan_and_start_are_read_as_commands_and_nothing_longer() {
    assert_eq!(parse("/plan fix the login"), Some("fix the login"));
    assert_eq!(parse("  /plan"), Some(""));
    assert_eq!(parse("/planner x"), None);
    assert_eq!(parse("plan x"), None);
    assert!(parse_start("/start"));
    assert!(parse_start(" /start "));
    assert!(!parse_start("/start now"));
    assert!(!parse_start("/started"));
}

#[test]
fn each_agent_is_held_by_its_layer() {
    assert_eq!(readonly::hold("claude"), Hold::Mode);
    assert_eq!(readonly::hold("opencode"), Hold::Gate);
    assert_eq!(readonly::hold("gemini"), Hold::Copy);
    assert!(Hold::Mode.in_place() && Hold::Gate.in_place() && !Hold::Copy.in_place());
}

#[test]
fn parts_that_wait_on_each_other_in_a_loop_are_refused() {
    let part = |title: &str, after: Option<&str>| start::Part {
        title: title.into(),
        brief: String::new(),
        after: after.map(Into::into),
    };
    let chain = [part("a", None), part("b", Some("a")), part("c", Some("b"))];
    assert!(!start::parts_loop(&chain));
    assert!(!start::parts_loop(&[part("a", Some("a")), part("b", None)]), "a part after itself follows none");
    assert!(start::parts_loop(&[part("a", Some("b")), part("b", Some("a"))]));
    assert!(start::parts_loop(&[part("x", None), part("a", Some("c")), part("b", Some("a")), part("c", Some("b"))]));
}

pub(super) fn plan_with_start_card(hub: &Arc<Hub>) -> (BotConfig, String) {
    plan_for(hub, "b1", "thread-1")
}

fn plan_for(hub: &Arc<Hub>, bot_id: &str, thread_id: &str) -> (BotConfig, String) {
    let cfg = bot(bot_id, "Mika", "/tmp");
    let thread = BotConfig { id: thread_id.into(), thread_of: Some(cfg.id.clone()), plan: true, ..cfg.clone() };
    hub.store.save_bot(&cfg).unwrap();
    hub.store.save_bot(&thread).unwrap();
    let task = json!({"id": "p1", "kind": "plan", "title": "Login", "brief": "x", "status": "done",
        "order": 0, "createdAt": 0, "thread": thread.id, "source": {"kind": "user"}});
    hub.store.kv_set(&tasks::key(bot_id), &json!([task]).to_string()).unwrap();
    tools::call(hub, &thread.id, tools::SAVE, &json!({"text": "# Login"})).unwrap();
    tools::call(hub, &thread.id, tools::PROPOSE, &json!({})).unwrap();
    let card = plan_task(&hub.store, bot_id, "p1").unwrap().start_card.unwrap();
    (thread, card)
}

#[tokio::test]
async fn plan_start_command_refuses_a_retried_thread_at_the_box_lock() {
    let hub = hub();
    let (old, _) = plan_with_start_card(&hub);
    let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
    owner.max_threads = Some(0);
    hub.store.save_bot(&owner).unwrap();
    let current = BotConfig { id: "thread-2".into(), ..old.clone() };
    hub.store.save_bot(&current).unwrap();
    hub.store.save_plan(&current.id, "First draft", "first draft", 1).unwrap();
    let latest = hub.store.save_plan(&current.id, "Replacement", "replacement plan", 2).unwrap();
    tasks::change(&hub, "b1", |all| {
        let plan = tasks::find(all, "p1")?;
        plan.thread = Some(current.id.clone());
        plan.start_card = None;
        plan.copy_of = Some("/tmp/replacement-project".into());
        Ok(())
    })
    .unwrap();

    // The send saw `old` before retry replaced that thread on the same task.
    let mut changes = hub.events.subscribe();
    let before = hub.store.kv_get(&tasks::key("b1"));
    let nonce = "start-command";
    let error = start::by_command(&hub, "b1", "p1", Some(&old.id), "/start", nonce).unwrap_err();
    assert_eq!(analytics::category(&error), "thread_changed");
    assert_eq!(hub.store.kv_get(&tasks::key("b1")), before);
    assert!(hub.store.find_by_nonce(&old.id, nonce).is_none());
    assert!(hub.store.find_by_nonce(&current.id, nonce).is_none());
    assert!(changes.try_recv().is_err());

    let send = |expected| super::super::thread::message(&hub, "b1", "p1", expected, "/start", &[], nonce);
    let sent = send(Some(&current.id)).unwrap();
    assert_eq!(sent["entry"]["botId"], current.id);
    let repeated = send(None).unwrap();
    assert_eq!(repeated["entry"], sent["entry"]);
    assert!(repeated["queued"].is_null());
    let plan = plan_task(&hub.store, "b1", "p1").unwrap();
    assert_eq!(plan.started.len(), 1);
    let all = tasks::load(&hub.store, "b1");
    let work = all.iter().find(|task| task.id == plan.started[0]).unwrap();
    assert_eq!(work.from_plan.as_ref().unwrap().version, latest.version);
    assert_eq!(work.title, latest.title);
    assert_eq!(work.setup.cwd, plan.copy_of);

    let events = hub.analytics.take_events();
    let refused: Vec<_> = events.iter().filter(|e| e["event"] == "plan_work_thread_changed").collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0]["properties"]["via"], "command");
    assert_eq!(events.iter().filter(|e| e["event"] == "plan_work_started").count(), 1);
}

#[tokio::test]
async fn a_saved_typed_start_recovers_the_exact_card_without_replaying_the_message() {
    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
    owner.max_threads = Some(0);
    hub.store.save_bot(&owner).unwrap();
    let mut all = tasks::load(&hub.store, "b1");
    let data = json!({"text": "1", "clientNonce": "before-apply"});
    let (saved, added, _) = start::save_reply(&hub, "b1", &mut all, "p1", &thread, &card, data).unwrap();
    assert!(added);
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, [] as [String; 0]);

    hub.analytics.set_enabled(&hub.store, false).unwrap();
    hub.start().unwrap();
    let plan = plan_task(&hub.store, "b1", "p1").unwrap();
    assert_eq!(plan.started.len(), 1, "the exact saved choice should apply on restart");
    assert_eq!(hub.store.entry(&card).unwrap().data["selected"], "Start working");
    let work = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == plan.started[0]).unwrap();
    assert_eq!(work.from_plan.unwrap().version, 1);
    let retry =
        super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "/start", &[], "before-apply").unwrap();
    assert_eq!(retry["entry"]["id"], saved.id);
    assert_eq!(retry["entry"]["data"]["status"], "sent");
    assert_eq!(retry["entry"]["data"]["planStartChoice"]["outcome"], "applied");
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, plan.started);
    assert!(left_queued(&hub).iter().all(|entry| entry.id != saved.id));
    hub.shutdown().await;
}

pub(super) fn save_unsettled_choice(hub: &Hub, thread: &BotConfig, card: &str) -> Entry {
    let data = json!({"text": "1", "clientNonce": "choice"});
    let mut all = tasks::load(&hub.store, thread.owner());
    let (saved, added, typed) = start::save_reply(hub, thread.owner(), &mut all, "p1", thread, card, data).unwrap();
    assert!(added && typed);
    assert!(saved.pending_plan_start_choice());
    saved
}

#[tokio::test]
async fn a_nonce_retry_settles_the_saved_choice_not_the_replacement_text() {
    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
    owner.max_threads = Some(0);
    hub.store.save_bot(&owner).unwrap();
    let saved = save_unsettled_choice(&hub, &thread, &card);
    let mut actor = hub.attach_bot_for_test(&thread.id);
    let send = || super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "Not yet", &[], "choice");
    for _ in 0..2 {
        let retry = send().unwrap();
        assert_eq!(retry["entry"]["id"], saved.id);
        assert_eq!(retry["entry"]["data"]["text"], "1");
        assert_eq!(retry["entry"]["data"]["status"], "sent");
        assert_eq!(retry["entry"]["data"]["planStartChoice"]["outcome"], "applied");
        assert!(retry["reopened"].is_null() && retry["queued"].is_null());
    }
    assert!(
        std::iter::from_fn(|| actor.try_recv().ok())
            .all(|cmd| { !matches!(cmd, Cmd::Send { .. } | Cmd::SendWhen { .. }) }),
        "the saved choice is not replayed to the actor"
    );
    assert_eq!(hub.store.entry(&card).unwrap().data["selected"], "Start working");
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started.len(), 1);
}

pub(super) fn durable_plan_fixture(test: impl AsyncFnOnce(&Path, &dyn Fn() -> Arc<Hub>)) {
    let dir = std::env::temp_dir().join(format!("codync-plan-choice-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = || {
        let identity = Identity::load_or_create(&dir).unwrap();
        Hub::new(Store::open(&dir.join("test.db")).unwrap(), "test".into(), identity, "token".into(), 0)
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(test(&dir, &open));
    // Startup watchers hold the store until the test runtime stops.
    drop(runtime);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn refuse_work_starts(db: &rusqlite::Connection) {
    db.execute_batch(
        "CREATE TRIGGER refuse_work BEFORE UPDATE ON kv WHEN OLD.k = 'work.b1' AND json_array_length(NEW.v) > 1
         BEGIN SELECT RAISE(ABORT, 'fixture choice settlement failure'); END;",
    )
    .unwrap();
}

#[test]
fn a_nonce_retry_releases_the_original_typed_choice_handoff_once() {
    durable_plan_fixture(check_nonce_retry_releases_handoff);
}

async fn check_nonce_retry_releases_handoff(dir: &Path, open: &dyn Fn() -> Arc<Hub>) {
    use tokio::sync::oneshot::error::TryRecvError;

    let hub = open();
    let (thread, card) = plan_with_start_card(&hub);
    let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
    owner.max_threads = Some(0);
    hub.store.save_bot(&owner).unwrap();
    tasks::change(&hub, "b1", |all| {
        tasks::find(all, "p1")?.status = Status::Working;
        Ok(())
    })
    .unwrap();
    let mut actor = hub.attach_bot_for_test(&thread.id);
    let saved = {
        let _box = hub.work.boxes.locked();
        let saved = save_unsettled_choice(&hub, &thread, &card);
        start::queue_typed_choice(&hub, &thread, &saved).unwrap();
        saved
    };
    let Cmd::SendWhen { entry_id, text, mut ready, .. } = actor.try_recv().unwrap() else {
        panic!("expected a gated send to the plan actor");
    };
    assert_eq!(entry_id, saved.id);
    assert_eq!(text, crate::chat::prompt::of_entry(&hub, &thread, &saved));
    assert_eq!(ready.try_recv(), Err(TryRecvError::Empty));

    let db = rusqlite::Connection::open(dir.join("test.db")).unwrap();
    refuse_work_starts(&db);
    let retry = || super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "Not yet", &[], "choice");
    assert!(format!("{:#}", retry().unwrap_err()).contains("fixture choice settlement failure"));
    assert!(hub.store.entry(&saved.id).unwrap().pending_plan_start_choice());
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, [] as [String; 0]);
    assert_eq!(ready.try_recv(), Err(TryRecvError::Empty));
    db.execute_batch("DROP TRIGGER refuse_work;").unwrap();

    let duplicate = retry().unwrap();
    assert_eq!(duplicate["entry"]["id"], saved.id);
    assert_eq!(duplicate["entry"]["data"]["text"], "1");
    assert_eq!(duplicate["entry"]["data"]["status"], "queued");
    assert_eq!(duplicate["entry"]["data"]["planStartChoice"]["outcome"], "applied");
    assert_eq!(hub.store.entry(&card).unwrap().data["selected"], "Start working");
    assert_eq!(ready.try_recv(), Ok(()));

    let started = plan_task(&hub.store, "b1", "p1").unwrap().started;
    assert_eq!(started.len(), 1);
    let original = start::apply_typed_choice(&hub, &saved, start::ChoiceAttempt::Original).unwrap();
    assert_eq!(json!(original), duplicate["entry"]);
    assert_eq!(retry().unwrap()["entry"], duplicate["entry"]);
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, started);
    assert!(actor.try_recv().is_err());
    let events = hub.analytics.take_events();
    let mut handoffs = events.iter().filter(|event| event["event"] == "plan_start_choice_handoff");
    let properties = &handoffs.next().unwrap()["properties"];
    assert_eq!(properties["outcome"], "retry_released");
    assert!(handoffs.next().is_none());
    for key in ["text", "choice", "entryId", "threadId", "cardId", "botId", "taskId", "clientNonce", "folder"] {
        assert!(properties.get(key).is_none(), "{key} was captured");
    }
    assert_eq!(events.iter().filter(|event| event["event"] == "plan_work_started").count(), 1);
    hub.shutdown().await;
}

#[test]
fn a_settlement_write_failure_defers_only_that_choice_until_the_next_host_start() {
    durable_plan_fixture(check_settlement_write_failure);
}

async fn check_settlement_write_failure(dir: &Path, open: &dyn Fn() -> Arc<Hub>) {
    let hub = open();
    hub.analytics.set_enabled(&hub.store, false).unwrap();
    let (thread, card) = plan_with_start_card(&hub);
    let (other_thread, other_card) = plan_for(&hub, "b2", "thread-2");
    for id in ["b1", "b2"] {
        let mut owner = hub.store.bot(id).unwrap().unwrap().config;
        owner.max_threads = Some(0);
        hub.store.save_bot(&owner).unwrap();
    }
    tasks::change(&hub, "b1", |all| {
        let task = tasks::find(all, "p1")?;
        task.status = Status::Working;
        task.source = Source::Bot;
        Ok(())
    })
    .unwrap();
    let saved = save_unsettled_choice(&hub, &thread, &card);
    let other = save_unsettled_choice(&hub, &other_thread, &other_card);
    let followup = hub
        .add_entry(
            &Lane::main(&thread.id),
            EntryKind::User,
            saved.turn + 1,
            &json!({"text": "Follow-up", "status": "queued"}),
        )
        .unwrap();
    let db = rusqlite::Connection::open(dir.join("test.db")).unwrap();
    refuse_work_starts(&db);

    let mut actor = hub.attach_bot_for_test(&thread.id);
    {
        let _box = hub.work.boxes.locked();
        start::queue_typed_choice(&hub, &thread, &saved).unwrap();
    }
    let Cmd::SendWhen { mut ready, .. } = actor.try_recv().unwrap() else {
        panic!("expected a gated send to the plan actor");
    };
    let error = start::apply_typed_choice(&hub, &saved, start::ChoiceAttempt::Original).unwrap_err();
    assert!(format!("{error:#}").contains("fixture choice settlement failure"));
    assert_eq!(ready.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Closed));

    drop(hub);
    let first = open();
    first.start().unwrap();
    assert!(first.has_actor("b2"));
    assert_eq!(first.store.entry(&other.id).unwrap().data["planStartChoice"]["outcome"], "applied");
    let other_work = plan_task(&first.store, "b2", "p1").unwrap().started;
    assert_eq!(other_work.len(), 1);
    assert_eq!(first.store.entry(&saved.id).unwrap().rev, saved.rev);
    assert_eq!(first.store.entry(&followup.id).unwrap().rev, followup.rev);
    assert!(!first.has_actor(&thread.id));
    assert_eq!(first.store.entry(&card).unwrap().data["status"], "pending");
    let deferred = plan_task(&first.store, "b1", "p1").unwrap();
    assert_eq!(deferred.status, Status::Working);
    assert_eq!(deferred.thread.as_deref(), Some(thread.id.as_str()));
    assert_eq!(deferred.started, [] as [String; 0]);
    first.shutdown().await;

    let probe = open();
    probe.analytics.set_enabled(&probe.store, true).unwrap();
    assert!(start::restore_typed_choices(&probe).unwrap().contains(&card));
    let events = probe.analytics.take_events();
    probe.analytics.set_enabled(&probe.store, false).unwrap();
    let deferred_events: Vec<_> =
        events.iter().filter(|e| e["event"] == "plan_start_choice_recovery_deferred").collect();
    assert_eq!(deferred_events.len(), 1);
    let properties = deferred_events[0]["properties"].as_object().unwrap();
    for key in ["text", "choice", "cardId", "botId", "taskId", "threadId", "entryId"] {
        assert!(!properties.contains_key(key), "{key} was captured");
    }
    drop(probe);

    db.execute_batch("DROP TRIGGER refuse_work;").unwrap();
    let second = open();
    let sends = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = sends.clone();
    let followup_id = followup.id.clone();
    let thread_id = thread.id.clone();
    second.observe_send_for_test(move |_, bot, cmd| {
        if bot == thread_id && matches!(cmd, Cmd::Send { entry_id, .. } if entry_id == &followup_id) {
            observed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });
    second.start().unwrap();
    assert_eq!(second.store.entry(&saved.id).unwrap().data["planStartChoice"]["outcome"], "applied");
    assert_eq!(second.store.entry(&card).unwrap().data["selected"], "Start working");
    assert_eq!(plan_task(&second.store, "b1", "p1").unwrap().started.len(), 1);
    assert_eq!(plan_task(&second.store, "b2", "p1").unwrap().started, other_work);
    assert!(second.has_actor(&thread.id));
    assert_eq!(sends.load(std::sync::atomic::Ordering::Relaxed), 1);
    second.shutdown().await;
}

#[tokio::test]
async fn recovery_keeps_answered_cards_and_never_duplicates_their_work() {
    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
    owner.max_threads = Some(0);
    hub.store.save_bot(&owner).unwrap();
    let saved = save_unsettled_choice(&hub, &thread, &card);
    let open = hub.store.entry(&card).unwrap();
    start::answer(&hub, &open, "Start working").unwrap();
    let done = hub.store.entry(&card).unwrap();
    let before = plan_task(&hub.store, "b1", "p1").unwrap().started;
    assert_eq!(before.len(), 1);
    let links = |chat: &str, key: &str| {
        hub.store
            .history(chat, i64::MAX, 20)
            .unwrap()
            .into_iter()
            .filter(|e| !e.data[key].is_null())
            .collect::<Vec<_>>()
    };

    for _ in 0..2 {
        start::restore_typed_choices(&hub).unwrap();
        assert_eq!(hub.store.entry(&card).unwrap().rev, done.rev);
        assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, before);
        let receipt = hub.store.entry(&saved.id).unwrap();
        assert_eq!(receipt.data["planStartChoice"]["outcome"], "applied");
        assert_eq!(receipt.data["status"], "sent");
        let owner_reports = links("b1", "planThread");
        let plan_reports = links(&thread.id, "planWork");
        assert_eq!(owner_reports.len(), 1);
        assert_eq!(owner_reports[0].data["text"], "Working from plan · Login");
        assert_eq!(plan_reports.len(), 1);
        assert_eq!(plan_reports[0].data["planWork"], json!(before));
    }
}

#[tokio::test]
async fn recovery_does_not_answer_a_new_card_or_start_an_older_plan_version() {
    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    let saved = save_unsettled_choice(&hub, &thread, &card);
    let lane = Lane::main(&thread.id);
    tasks::change(&hub, "b1", |all| {
        tasks::find(all, "p1")?.status = Status::Working;
        Ok(())
    })
    .unwrap();
    let ordinary = crate::chat::messages::save(&hub, &thread, json!({"text": "Keep guest access off"})).unwrap();
    let agent_history =
        || hub.store.messages_after(&lane, 0, 20).unwrap().into_iter().map(|e| e.id).collect::<Vec<_>>();
    assert!(agent_history().iter().eq([&ordinary.id]), "a pending choice is not model context");
    // Another plan save was committed but hadn't yet expired the old card when the host stopped.
    hub.store.save_plan(&thread.id, "New", "# New version", 2).unwrap();
    start::restore_typed_choices(&hub).unwrap();
    assert_eq!(hub.store.entry(&card).unwrap().data["status"], "pending");
    hub.store.expire_pending().unwrap();
    tools::call(&hub, &thread.id, tools::PROPOSE, &json!({})).unwrap();
    let replacement = plan_task(&hub.store, "b1", "p1").unwrap().start_card.unwrap();
    let mut actor = hub.attach_bot_for_test(&thread.id);

    start::restore_typed_choices(&hub).unwrap();
    hand_on_queued(&hub, left_queued(&hub).iter());
    let response = super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "/start", &[], "choice").unwrap();
    assert_eq!(response["entry"]["id"], saved.id);
    assert_eq!(response["entry"]["data"]["status"], "failed");
    assert_eq!(response["entry"]["data"]["planStartChoice"]["reason"], "target_changed");
    assert_eq!(hub.store.entry(&replacement).unwrap().data["status"], "pending");
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, [] as [String; 0]);
    assert!(matches!(actor.try_recv(), Ok(Cmd::Send { entry_id, text, .. })
        if entry_id == ordinary.id && text.contains("Keep guest access off")));
    assert!(actor.try_recv().is_err());
    assert_eq!(agent_history(), [ordinary.id], "a refused choice is not model context on restart");
    assert!(
        hub.store
            .history(&thread.id, i64::MAX, 30)
            .unwrap()
            .iter()
            .any(|entry| { entry.data["text"] == "Start Work choice not applied: the plan or work target changed." })
    );
}

#[tokio::test]
async fn recovery_leaves_an_expired_card_or_a_claim_without_a_receipt_unapplied() {
    for (expired, reason) in [(true, "card_expired"), (false, "ambiguous")] {
        let hub = hub();
        let (thread, card) = plan_with_start_card(&hub);
        let saved = save_unsettled_choice(&hub, &thread, &card);
        if expired {
            hub.store.expire_pending().unwrap();
        } else {
            tasks::change(&hub, "b1", |all| {
                tasks::find(all, "p1")?.start_card = None;
                Ok(())
            })
            .unwrap();
        }
        let current = hub.store.entry(&card).unwrap();
        start::restore_typed_choices(&hub).unwrap();
        assert_eq!(hub.store.entry(&card).unwrap().rev, current.rev);
        assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, [] as [String; 0]);
        let receipt = hub.store.entry(&saved.id).unwrap();
        assert_eq!(receipt.data["planStartChoice"]["reason"], reason);
        assert_eq!(receipt.data["status"], "failed");
    }
}

#[tokio::test]
async fn typed_start_applies_to_original_card_before_agent_can_replace_it() {
    use super::super::thread::{self, Author};

    let hub = hub();
    let (plan_thread, original) = plan_with_start_card(&hub);
    let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
    owner.max_threads = Some(0);
    hub.store.save_bot(&owner).unwrap();
    let mut actor = hub.attach_bot_for_test(&plan_thread.id);
    let text = "Start working";
    let nonce = "start-work";
    let sent = on_message(&hub, "b1", "p1", Some(&plan_thread.id), text, nonce, |start_card| {
        let author = Author::User { uploads: &[], expected: Some(&plan_thread.id), start_card };
        let sent = thread::send(&hub, "b1", "p1", text, nonce, author, |_, _| Ok(()))?;
        let Cmd::SendWhen { entry_id, text: prompt, mut ready, .. } = actor.try_recv().unwrap() else {
            panic!("expected a gated send to the plan actor");
        };
        assert_eq!(sent["entry"]["id"], entry_id);
        assert!(prompt.contains(text));
        assert_eq!(ready.try_recv(), Ok(()));
        // Let the agent replace the plan as soon as it receives the message.
        assert_eq!(tools::call(&hub, &plan_thread.id, tools::SAVE, &json!({"text": "# Revised"}))?["version"], 2);
        tools::call(&hub, &plan_thread.id, tools::PROPOSE, &json!({}))?;
        Ok(sent)
    })
    .unwrap();
    assert_eq!((sent["reopened"].as_bool(), sent["queued"].as_bool()), (Some(true), Some(false)));

    let original = hub.store.entry(&original).unwrap();
    assert_eq!(original.data["status"], "answered", "the replacement save must not expire the user's choice");
    assert_eq!(original.data["selected"], text);
    let plan = plan_task(&hub.store, "b1", "p1").unwrap();
    let replacement = hub.store.entry(plan.start_card.as_deref().unwrap()).unwrap();
    assert_eq!(replacement.data["status"], "pending");
    assert_eq!(replacement.data["planStart"]["version"], 2);
    assert_eq!(plan.started.len(), 1);
    let work = tasks::load(&hub.store, "b1").into_iter().find(|t| t.id == plan.started[0]).unwrap();
    let from = work.from_plan.unwrap();
    assert_eq!((from.task.as_str(), from.version), ("p1", 1));
    assert!(matches!(work.source, Source::Bot));
    assert!(work.brief.contains("# Login") && !work.brief.contains("# Revised"));

    let duplicate = thread::message(&hub, "b1", "p1", Some(&plan_thread.id), text, &[], nonce).unwrap();
    assert_eq!(duplicate["entry"]["id"], sent["entry"]["id"]);
    assert!(duplicate["reopened"].is_null() && duplicate["queued"].is_null());
    assert!(actor.try_recv().is_err());
    assert_eq!(hub.store.entry(&replacement.id).unwrap().data["status"], "pending");
}

#[tokio::test]
async fn a_typed_start_does_not_apply_when_the_actor_rejects_the_send() {
    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    drop(hub.attach_bot_for_test(&thread.id));
    let send = || super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "1", &[], "start-work");

    assert!(format!("{:#}", send().unwrap_err()).contains("bot stopped"));
    let saved = hub.store.find_by_nonce(&thread.id, "start-work").unwrap();
    let mut actor = hub.attach_bot_for_test(&thread.id);
    let duplicate = send().unwrap();
    assert_eq!(duplicate["entry"]["id"], saved.id);
    assert!(duplicate["reopened"].is_null() && duplicate["queued"].is_null());
    assert!(actor.try_recv().is_err());
    let plan = plan_task(&hub.store, "b1", "p1").unwrap();
    assert_eq!(plan.status, Status::Done);
    assert_eq!(plan.start_card.as_deref(), Some(card.as_str()));
    assert_eq!(plan.started, [] as [String; 0]);
    assert_eq!(hub.store.entry(&card).unwrap().data["status"], "pending");
}

#[tokio::test]
async fn a_queued_typed_choice_applies_without_waiting_for_the_running_turn() {
    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    tasks::change(&hub, "b1", |all| {
        tasks::find(all, "p1")?.status = Status::Working;
        Ok(())
    })
    .unwrap();
    hub.set_runtime(&thread.id, |runtime| runtime.status = crate::hub::BotStatus::Working);
    let mut actor = hub.attach_bot_for_test(&thread.id);

    let sent = super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "2", &[], "not-yet").unwrap();
    assert_eq!((sent["reopened"].as_bool(), sent["queued"].as_bool()), (Some(false), Some(true)));
    let Cmd::SendWhen { mut ready, .. } = actor.try_recv().unwrap() else {
        panic!("expected a gated send to the plan actor");
    };
    assert_eq!(ready.try_recv(), Ok(()));
    assert_eq!(hub.store.entry(&card).unwrap().data["selected"], "Not yet");
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, [] as [String; 0]);
}

#[tokio::test]
async fn a_stale_choice_cannot_answer_a_replacement_and_partial_text_is_feedback() {
    use super::super::thread::{self, Author};

    let hub = hub();
    let (plan_thread, original) = plan_with_start_card(&hub);
    let mut actor = hub.attach_bot_for_test(&plan_thread.id);
    let stale = on_message(&hub, "b1", "p1", Some(&plan_thread.id), "1", "stale", |start_card| {
        assert_eq!(start_card, Some(original.as_str()));
        tools::call(&hub, &plan_thread.id, tools::SAVE, &json!({"text": "# Revised"}))?;
        tools::call(&hub, &plan_thread.id, tools::PROPOSE, &json!({}))?;
        let author = Author::User { uploads: &[], expected: Some(&plan_thread.id), start_card };
        thread::send(&hub, "b1", "p1", "1", "stale", author, |_, _| Ok(()))
    })
    .unwrap();
    assert_eq!(stale["entry"]["data"]["status"], "failed");
    assert_eq!(stale["entry"]["data"]["planStartChoice"]["reason"], "card_expired");
    let Cmd::SendWhen { mut ready, .. } = actor.try_recv().unwrap() else {
        panic!("expected a gated send to the plan actor");
    };
    assert_eq!(ready.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Closed));
    let plan = plan_task(&hub.store, "b1", "p1").unwrap();
    let replacement = plan.start_card.unwrap();
    assert_eq!(plan.started, [] as [String; 0]);
    assert_eq!(hub.store.entry(&replacement).unwrap().data["status"], "pending");

    let sent = thread::message(&hub, "b1", "p1", Some(&plan_thread.id), "Start", &[], "partial").unwrap();
    assert!(matches!(actor.try_recv().unwrap(), Cmd::Send { .. }));
    assert_eq!(sent["entry"]["data"]["planFeedback"]["taskId"], "p1");
    assert_eq!(hub.store.entry(&replacement).unwrap().data["status"], "expired");
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, [] as [String; 0]);
}

#[tokio::test]
async fn a_typed_reply_does_not_start_work_from_a_rewound_card() {
    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    let mut owner = hub.store.bot("b1").unwrap().unwrap().config;
    owner.max_threads = Some(0);
    hub.store.save_bot(&owner).unwrap();
    let card = hub.store.entry(&card).unwrap();
    hub.rewind_entries(&thread.id, card.seq, card.turn).unwrap();
    let task = plan_task(&hub.store, "b1", "p1").unwrap();
    assert_eq!(task.start_card.as_deref(), Some(card.id.as_str()));
    assert!(open_start_card(&hub.store, &task).is_none());
    let mut actor = hub.attach_bot_for_test(&thread.id);

    let sent = super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "1", &[], "rewound").unwrap();

    assert!(plan_task(&hub.store, "b1", "p1").unwrap().started.is_empty(), "a hidden card must not start work");
    assert!(matches!(actor.try_recv().unwrap(), Cmd::Send { entry_id, .. } if sent["entry"]["id"] == entry_id));
    let hidden = hub.store.entry(&card.id).unwrap();
    assert_eq!(hidden.data["removed"], true);
    assert_eq!(hidden.data["status"], "pending");
}

#[tokio::test]
async fn plan_feedback_closes_its_start_card_before_actor_handoff() {
    let hub = hub();
    let (thread, old) = plan_with_start_card(&hub);
    let mut actor = hub.attach_bot_for_test(&thread.id);
    hub.observe_send_for_test(move |hub, bot, cmd| {
        let Cmd::Send { entry_id, .. } = cmd else { return };
        assert_eq!(bot, "thread-1");
        let saved = hub.store.find_by_nonce("thread-1", "feedback").expect("feedback is saved before handoff");
        assert_eq!(&saved.id, entry_id);
        let card = hub.store.entry(&old).expect("old card remains in the transcript");
        assert_eq!(card.data["status"], "expired", "at actor handoff, the exact old card is already closed");
        let plan = plan_task(&hub.store, "b1", "p1").unwrap();
        assert_eq!(plan.start_card, None, "the same plan can be proposed again");
        assert_eq!(plan.status, Status::Done, "the reopen is not committed until the handoff succeeds");
    });

    let sent =
        super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "use two threads instead", &[], "feedback")
            .unwrap();
    assert_eq!((sent["reopened"].as_bool(), sent["queued"].as_bool()), (Some(true), Some(false)));
    assert!(matches!(actor.try_recv().unwrap(), Cmd::Send { entry_id, .. } if sent["entry"]["id"] == entry_id));
    assert_eq!(tools::call(&hub, &thread.id, tools::PROPOSE, &json!({})).unwrap()["version"], 1);
}

#[tokio::test]
async fn plan_feedback_rolls_back_when_clearing_its_start_card_fails() {
    let dir = std::env::temp_dir().join(format!("codync-plan-feedback-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.db");
    let identity = Identity::load_or_create(&dir).unwrap();
    let hub = Hub::new(Store::open(&path).unwrap(), "test".into(), identity, "token".into(), 0);
    let (thread, card) = plan_with_start_card(&hub);
    let mut actor = hub.attach_bot_for_test(&thread.id);
    let mut events = hub.events.subscribe();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_card_clear BEFORE UPDATE ON kv WHEN OLD.k = 'work.b1'
         BEGIN SELECT RAISE(ABORT, 'fixture save failure'); END;",
    )
    .unwrap();
    let send = || {
        super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "use two threads instead", &[], "feedback")
    };

    assert!(format!("{:#}", send().unwrap_err()).contains("fixture save failure"));
    let plan = plan_task(&hub.store, "b1", "p1").unwrap();
    assert_eq!(plan.status, Status::Done);
    assert_eq!(plan.start_card.as_deref(), Some(card.as_str()));
    assert_eq!(hub.store.entry(&card).unwrap().data["status"], "pending");
    assert!(hub.store.find_by_nonce(&thread.id, "feedback").is_none());
    assert!(actor.try_recv().is_err());
    assert!(events.try_recv().is_err());

    db.execute_batch("DROP TRIGGER reject_card_clear;").unwrap();
    let sent = send().unwrap();
    assert_eq!((sent["reopened"].as_bool(), sent["queued"].as_bool()), (Some(true), Some(false)));
    assert_eq!(hub.store.entry(&card).unwrap().data["status"], "expired");
    assert!(matches!(actor.try_recv().unwrap(), Cmd::Send { entry_id, .. } if sent["entry"]["id"] == entry_id));
    let mut accepted = hub.store.find_by_nonce(&thread.id, "feedback").unwrap();
    accepted.data["status"] = "sent".into();
    hub.store.update_entry(&accepted.id, &accepted.data).unwrap();
    let duplicate = send().unwrap();
    assert_eq!(duplicate["entry"]["id"], sent["entry"]["id"]);
    assert!(duplicate["reopened"].is_null() && duplicate["queued"].is_null());
    assert!(actor.try_recv().is_err());
    drop(db);
    drop(hub);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn same_nonce_recovers_plan_feedback_after_actor_channel_closes() {
    use crate::api::{devices::Caller, dispatch};

    let hub = hub();
    let (thread, card) = plan_with_start_card(&hub);
    drop(hub.attach_bot_for_test(&thread.id));
    let send = |expected: &str, text: &str| {
        dispatch(
            &hub,
            &Caller::Local,
            "send",
            json!({
                "botId": "b1", "taskId": "p1", "expectedThreadId": expected,
                "text": text, "clientNonce": "feedback",
            }),
        )
    };

    let error = send(&thread.id, "use two threads instead").await.unwrap_err();
    assert!(format!("{error:#}").contains("bot stopped"));
    assert_eq!(analytics::category(&error), "plan_feedback_handoff");
    let saved = hub.store.find_by_nonce(&thread.id, "feedback").unwrap();
    assert_eq!(hub.store.entry(&card).unwrap().data["status"], "expired");
    tools::call(&hub, &thread.id, tools::PROPOSE, &json!({})).unwrap();
    let later = plan_task(&hub.store, "b1", "p1").unwrap().start_card.unwrap();
    let mut actor = hub.attach_bot_for_test(&thread.id);
    assert!(send("replaced", "Not yet").await.is_err());
    assert!(actor.try_recv().is_err());
    let retried = send(&thread.id, "/start").await.unwrap();
    assert_eq!(retried["entry"]["id"], saved.id);
    assert!(
        matches!(actor.try_recv(), Ok(Cmd::Send { entry_id, text, .. }) if entry_id == saved.id
        && text.contains("use two threads instead")),
        "a saved entry was never handed to the replacement actor"
    );
    assert_eq!(hub.store.entry(&later).unwrap().data["status"], "pending");
    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().started, Vec::<String>::new());
}

#[tokio::test]
async fn restart_does_not_replay_feedback_with_an_uncertain_agent_write() {
    let hub = hub();
    let (thread, _) = plan_with_start_card(&hub);
    let mut actor = hub.attach_bot_for_test(&thread.id);
    let send = || super::super::thread::message(&hub, "b1", "p1", Some(&thread.id), "revise this", &[], "feedback");
    let first = send().unwrap();
    actor.try_recv().unwrap();
    let entry = hub.store.find_by_nonce(&thread.id, "feedback").unwrap();
    hub.mark_plan_feedback_handoff(&[entry.id], crate::store::PlanFeedbackHandoff::Writing, None).unwrap();

    hub.store.expire_pending().unwrap();
    assert!(hub.store.pending_plan_feedback().unwrap().is_empty());
    let retry = send().unwrap();
    assert_eq!(retry["entry"]["id"], first["entry"]["id"]);
    assert_eq!(retry["entry"]["data"]["status"], "failed");
    assert!(actor.try_recv().is_err());
}

#[tokio::test]
async fn restart_reopens_a_plan_before_its_earlier_queued_message() {
    let hub = hub();
    let (thread, _) = plan_with_start_card(&hub);
    tasks::change(&hub, "b1", |tasks| {
        let task = tasks::find(tasks, "p1")?;
        task.status = Status::Failed;
        task.failure = Some(crate::chat::work::Failure::Restart);
        task.restarted = true;
        Ok(())
    })
    .unwrap();
    let lane = Lane::main(&thread.id);
    let earlier = hub
        .store
        .insert_entry(
            &lane,
            EntryKind::User,
            1,
            &json!({
                "text": "Allow guest login", "status": "queued"
            }),
        )
        .unwrap();
    let feedback = hub
        .store
        .insert_entry(
            &lane,
            EntryKind::User,
            2,
            &json!({
                "text": "Keep guest login disabled", "status": "queued",
                "planFeedback": {"botId": "b1", "taskId": "p1"}
            }),
        )
        .unwrap();
    let mut actor = hub.attach_bot_for_test(&thread.id);
    hub.store.expire_pending().unwrap();
    hand_on_queued(&hub, left_queued(&hub).iter());

    assert_eq!(plan_task(&hub.store, "b1", "p1").unwrap().status, Status::Working);
    let handed_on = |cmd| match cmd {
        Cmd::Send { entry_id, .. } => entry_id,
        _ => panic!("expected a queued message"),
    };
    assert_eq!(handed_on(actor.try_recv().unwrap()), earlier.id);
    assert_eq!(handed_on(actor.try_recv().unwrap()), feedback.id);
    assert!(actor.try_recv().is_err());
    assert_eq!(hub.store.entry(&earlier.id).unwrap().data["status"], "queued");
    let diagnostics = analytics::tests::drained(&hub);
    let restored = diagnostics.iter().find(|e| e["event"] == "queued_message_restored").unwrap();
    assert_eq!(restored["properties"]["reason"], "plan_order_recovered");
    assert_eq!(restored["properties"]["outcome"], "sent");
    for key in ["text", "botId", "taskId", "entryId"] {
        assert!(restored["properties"].get(key).is_none());
    }
}

#[test]
fn a_plan_in_the_bots_own_folder_opens_where_the_os_sandbox_holds_it() {
    let own = "/Users/me/.codync/bots/b1/workspace";
    assert!(gate_cant_read(Hold::Mode, own) && gate_cant_read(Hold::Gate, own), "the gate denies its own files");
    assert!(!gate_cant_read(Hold::Sandbox, own), "the sandbox keeps the thread's folder readable");
    assert!(!gate_cant_read(Hold::Copy, own), "a copy lives outside the data folder");
    assert!(!gate_cant_read(Hold::Mode, "/Users/me/project"));
}
