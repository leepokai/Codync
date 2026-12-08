use super::super::requests::Full;
use super::*;

const MAX_PENDING_MESSAGES_PER_SENDER: usize = 16;

/// Turns on sender `a`'s limit on requests waiting to start (off by default), at 16.
fn limited(f: &Fixture) {
    f.hub.update_bot(&json!({"id": "a", "limits": {"waitingRequests": {"on": true, "at": 16}}})).unwrap();
}

#[tokio::test]
async fn sender_quota_survives_sender_stop_and_frees_on_recipient_stop() {
    let f = Fixture::new();
    limited(&f);
    // One thread at a time: the requests after this one wait in b's box, each holding a's place.
    f.message("BLOCK running work").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    for _ in 0..MAX_PENDING_MESSAGES_PER_SENDER {
        let result = f.message("queued message");
        assert!(result.is_ok());
    }
    let result = f.message("overflow");
    assert!(matches!(result.unwrap_err().downcast_ref(), Some(Full(16))));
    f.hub.send_cmd("a", Cmd::Stop).unwrap();
    f.until(|| !f.hub.team.0.locked().active.contains_key("a")).await;
    f.hub.team.start_turn("a", Turn::Chat(0));
    let result = f.message("a new sender turn cannot bypass its quota");
    assert!(matches!(result.unwrap_err().downcast_ref(), Some(Full(16))));
    f.sending("c");
    let result = call(&f.hub, "c", "c", "message_bot", &json!({"botId": "b", "message": "another sender"}));
    assert!(result.is_ok());
    f.until(|| f.waiting("b") == MAX_PENDING_MESSAGES_PER_SENDER + 1).await;
    f.stop_box("b");
    f.until(|| f.hub.team.0.locked().messages == 0 && f.idle("b") && f.idle("a")).await;
    assert!(f.hub.team.0.locked().messages_by_sender.is_empty());
    // The cancelled requests woke a, and its turn for them is over.
    f.sending("a");
    let receipt = f.message("after capacity released").unwrap();
    f.until(|| f.ended(&receipt, "completed")).await;
    assert_eq!(f.prompts().len(), 2);
    f.shutdown().await;
}

/// A lead that hands long jobs out isn't blocked by them: a request gives its place back once its recipient starts
/// it, so only requests still waiting to start count.
#[tokio::test]
async fn running_messages_free_sender_slots_when_started() {
    let f = Fixture::new();
    limited(&f);
    let result = f.message("BLOCK active message");
    assert!(result.is_ok());
    f.until(|| f.prompts().len() == 1).await;
    assert_eq!(f.hub.team.0.locked().messages, 0, "a running request holds no place");
    for _ in 0..MAX_PENDING_MESSAGES_PER_SENDER {
        let result = f.message("queued message");
        assert!(result.is_ok());
    }
    let result = f.message("the queue of requests waiting to start is full");
    assert!(matches!(result.unwrap_err().downcast_ref(), Some(Full(16))));
    f.hub.delete_bot("a").unwrap();
    assert_eq!(f.hub.team.0.locked().messages_by_sender["a"], MAX_PENDING_MESSAGES_PER_SENDER);
    std::fs::write(f.dir.join("b/release"), "").unwrap();
    f.until(|| f.hub.team.0.locked().messages == 0 && f.prompts().len() == MAX_PENDING_MESSAGES_PER_SENDER + 1).await;
    assert!(f.hub.team.0.locked().messages_by_sender.is_empty());
    f.until(|| f.idle("b")).await;
    f.shutdown().await;
}

#[tokio::test]
async fn failed_admission_and_recipient_failure_return_sender_slots() {
    let f = Fixture::new();
    let db = rusqlite::Connection::open(f.dir.join("test.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_message BEFORE INSERT ON entries
        WHEN NEW.bot_id = 'b' AND NEW.kind = 'notice'
        BEGIN SELECT RAISE(ABORT, 'fixture save failure'); END;",
    )
    .unwrap();
    let result = f.message("cannot persist recipient notice");
    assert!(result.is_err());
    assert!(f.hub.team.0.locked().messages_by_sender.is_empty());
    assert_eq!(f.hub.team.0.locked().messages, 0);
    db.execute_batch("DROP TRIGGER reject_message;").unwrap();
    let result = f.message("FAIL recipient prompt");
    let receipt = result.unwrap();
    f.until(|| f.ended(&receipt, "failed")).await;
    assert!(f.hub.team.0.locked().messages_by_sender.is_empty());
    drop(db);
    f.shutdown().await;
}
