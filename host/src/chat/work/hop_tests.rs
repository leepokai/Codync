use super::*;
use crate::chat::calls::context::tests::{bot, hub};

#[test]
fn missing_config_keeps_eight_and_the_last_handoff_is_admitted() {
    let hub = hub();
    let cfg: BotConfig = serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/tmp"}))
        .expect("old configuration");
    assert_eq!(cfg.max_task_hops, Some(8));
    hub.store.save_bot(&cfg).expect("saved");
    hub.work.answering("b", 7);
    assert_eq!(next_hop(&hub, "b"), Ok(8));
    hub.work.answering("b", 8);
    assert_eq!(next_hop(&hub, "b"), Err(HOPS_OVER));
    let notice = hub.store.history("b", i64::MAX, 10).expect("history").remove(0);
    assert_eq!(notice.data["maxTaskHops"], 8);
    assert_eq!(notice.data["continueChain"], true);
}

#[test]
fn budgets_are_per_bot_and_changes_apply_without_resetting_the_chain() {
    let hub = hub();
    let cfg = BotConfig { max_task_hops: Some(2), ..bot("b", "B", "/tmp") };
    hub.store.save_bot(&cfg).expect("saved");
    hub.store.save_bot(&bot("other", "Other", "/tmp")).expect("saved");
    hub.work.answering("b", 2);
    hub.work.answering("other", 2);
    assert_eq!(next_hop(&hub, "b"), Err(HOPS_OVER));
    assert_eq!(next_hop(&hub, "other"), Ok(3));
    hub.store.save_bot(&BotConfig { max_task_hops: Some(4), ..cfg.clone() }).expect("raised");
    assert_eq!(next_hop(&hub, "b"), Ok(3));
    hub.store.save_bot(&BotConfig { max_task_hops: Some(1), ..cfg }).expect("lowered");
    assert_eq!(next_hop(&hub, "b"), Err(HOPS_OVER));
    hub.work.answering("b", 0);
    assert_eq!(next_hop(&hub, "b"), Ok(1), "a user turn starts a fresh budget");
}

#[tokio::test]
async fn unlimited_survives_large_counts_and_never_wraps() {
    let hub = hub();
    let cfg = BotConfig { max_task_hops: None, ..bot("b", "B", "/tmp") };
    hub.store.save_bot(&cfg).expect("saved");
    for current in [255, 256, u64::from(u32::MAX), u64::MAX] {
        hub.work.answering("b", current);
        assert_eq!(next_hop(&hub, "b"), Ok(current.saturating_add(1)));
    }
    let task = Task::waiting("Long work", "x", None, None, 256);
    let saved = serde_json::to_value(&task).expect("encoded");
    assert_eq!(serde_json::from_value::<Task>(saved).expect("reloaded").hops, 256);
    assert!(hub.store.history("b", i64::MAX, 10).expect("history").is_empty());
    hub.team.start_turn("b", crate::chat::team::Turn::Chat(8));
    hub.store.save_bot(&bot("other", "Other", "/tmp")).expect("recipient");
    let error =
        crate::chat::team::call_async(&hub, "b", "b", "message_bot", &json!({"botId": "other", "message": "More"}))
            .await
            .expect_err("unlimited tasks do not raise the bot-message ceiling");
    assert!(error.to_string().contains("hop limit"), "{error}");
}

#[test]
fn setting_round_trips_and_old_patches_preserve_it() {
    let old = bot("b", "B", "/tmp");
    for value in [json!(1), json!(15), json!(u32::MAX), Value::Null] {
        let updated = crate::hub::patched(&old, &json!({"maxTaskHops": value})).expect("valid patch");
        crate::hub::validate(&updated).expect("valid setting");
        let saved = serde_json::to_value(&updated).expect("encoded");
        assert_eq!(saved["maxTaskHops"], value);
        let reread: BotConfig = serde_json::from_value(saved).expect("reloaded");
        let renamed = crate::hub::patched(&reread, &json!({"name": "Renamed"})).expect("old client patch");
        assert_eq!(renamed.max_task_hops, updated.max_task_hops);
    }
    for value in [json!(-1), json!(1.5), json!("8"), json!(true), json!(4294967296u64)] {
        assert!(crate::hub::patched(&old, &json!({"maxTaskHops": value})).is_err());
    }
    let zero = crate::hub::patched(&old, &json!({"maxTaskHops": 0})).expect("decoded");
    assert!(crate::hub::validate(&zero).is_err());
}
