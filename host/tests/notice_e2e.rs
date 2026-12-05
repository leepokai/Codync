//! A notice is a line a script puts in a bot's chat for the user to read: it is saved like any other entry, and the
//! bot's agent never runs for it, so an automation that only reports costs nothing.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::host::Host;
use serde_json::json;

#[tokio::test]
async fn a_notice_lands_in_the_chat_without_starting_a_turn() {
    let host = Host::start().await;
    let bot = host.bot("Worker", "ask").await;

    let answer = host.call("notice", json!({"botId": bot, "text": "  the nightly job found 3 things  "})).await;
    assert_eq!(answer["entry"]["kind"], "notice");
    assert_eq!(answer["entry"]["data"]["text"], "the nightly job found 3 things");

    let entries = host.call("history", json!({"botId": bot})).await["entries"].as_array().unwrap().clone();
    assert_eq!(entries.iter().filter(|e| e["kind"] == "notice").count(), 1);
    // The point of a notice: nothing was queued for the agent, so no turn ran.
    assert_eq!(entries.iter().filter(|e| e["kind"] == "user" || e["kind"] == "agent").count(), 0);

    assert_eq!(host.refused("notice", json!({"botId": bot, "text": "   "})).await, "empty notice");
    assert_eq!(host.refused("notice", json!({"botId": "nope", "text": "hi"})).await, "unknown bot");
}
