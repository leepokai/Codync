//! What came of a bot's talks, where the user stopped its chat meanwhile (docs/features/chat-messages/stopping.md).

use super::*;

/// A Stop drops nothing that waits for the chat, and nothing that waits takes the chat up again after it, a restart
/// included (#1792): its next turn reads it.
#[tokio::test]
async fn what_waits_as_the_user_stops_a_chat_goes_with_its_next_turn() {
    for restarts in [false, true] {
        let f = Fixture::new();
        f.send_to("a", "BLOCK user work").await;
        f.until(|| f.prompts_of("a").len() == 1).await;
        let receipt = f.message("work").unwrap();
        f.until(|| f.ended(&receipt, "answered") && f.unread("a") == 1).await;
        f.press_stop("a").await;
        f.until(|| f.idle("a")).await;
        let f = if restarts { f.restart().await } else { f };
        f.send_to("a", "next").await;
        f.until(|| f.finals("a").iter().any(|said| said == "reply: next")).await;
        assert_eq!(f.records_of("a"), Vec::<String>::new(), "restarts: {restarts}: the Stop holds");
        let next = f.all_prompts_of("a").pop().expect("the user's message");
        let record = record_with("");
        let read = next.contains(record.trim_end_matches('"')) && next.contains("reply: work");
        assert!(read, "restarts: {restarts}: nothing of it is lost: {next}");
        f.shutdown().await;
    }
}

/// Another bot goes on with what it was asked as the user stops the chat that asked. Its answer comes once nothing runs
/// there any more, and the user still hears of it.
#[tokio::test]
async fn an_answer_that_comes_after_a_stopped_turn_is_over_wakes_its_chat() {
    let f = Fixture::new();
    f.send_to("a", "BLOCK user work").await;
    f.until(|| f.prompts_of("a").len() == 1).await;
    let receipt = f.message("BLOCK the other's work").unwrap();
    f.until(|| f.prompts().len() == 1).await;
    f.press_stop("a").await;
    f.until(|| !f.hub.runtime("a").turn_runs()).await;
    f.release("b");
    f.until(|| f.ended(&receipt, "answered") && f.heard("a", 1)).await;
    assert!(f.records_of("a")[0].contains("reply: BLOCK the other's work"), "{:?}", f.records_of("a"));
    f.shutdown().await;
}
