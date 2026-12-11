use super::*;
use crate::agent::bot::Cmd;
use crate::chat::calls::context::tests::{bot, hub};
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

fn plan_with_start_card(hub: &Arc<Hub>) -> (BotConfig, String) {
    let cfg = bot("b1", "Mika", "/tmp");
    let thread = BotConfig { id: "thread-1".into(), thread_of: Some(cfg.id.clone()), plan: true, ..cfg.clone() };
    hub.store.save_bot(&cfg).unwrap();
    hub.store.save_bot(&thread).unwrap();
    let task = json!({"id": "p1", "kind": "plan", "title": "Login", "brief": "x", "status": "done",
        "order": 0, "createdAt": 0, "thread": thread.id, "source": {"kind": "user"}});
    hub.store.kv_set(&tasks::key("b1"), &json!([task]).to_string()).unwrap();
    tools::call(hub, &thread.id, tools::SAVE, &json!({"text": "# Login"})).unwrap();
    tools::call(hub, &thread.id, tools::PROPOSE, &json!({})).unwrap();
    let card = plan_task(&hub.store, "b1", "p1").unwrap().start_card.unwrap();
    (thread, card)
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
