//! Rewinding a chat through a real host and a fixture agent: the message and everything after it leave the chat, the
//! next message starts a new session told the chat up to there, the bot's folder can go back with it, and a running
//! turn is stopped first.

use common::host::Host;
use serde_json::{Value, json};
use std::time::Duration;

/// The chat's entries as a fresh client reads them.
async fn chat(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("entries").clone()
}

/// The id of the user's message that starts with `text`.
async fn message(host: &Host, bot: &str, text: &str) -> String {
    let entries = chat(host, bot).await;
    let found =
        entries.iter().find(|e| e["kind"] == "user" && e["data"]["text"].as_str().is_some_and(|t| t.starts_with(text)));
    found.unwrap_or_else(|| panic!("no message {text:?} in {entries:?}"))["id"].as_str().expect("an id").to_owned()
}

fn texts(entries: &[Value]) -> Vec<String> {
    entries.iter().filter_map(|e| e["data"]["text"].as_str()).map(str::to_owned).collect()
}

#[tokio::test]
async fn a_rewind_takes_the_chat_and_folder_back_and_goes_on_in_a_new_session() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Rewinds", "rewind_agent.py", "").await;
    host.reply(&bot, "one WRITE a.txt").await;
    host.reply(&bot, "two WRITE b.txt").await;
    let folder = host.workspace(&bot);
    assert!(folder.join("b.txt").exists());

    let two = message(&host, &bot, "two").await;
    let point = host.call("rewindPoint", json!({"botId": bot, "entryId": two})).await;
    assert_eq!(point["folder"], true, "its turn started from a version of the folder");
    let done = host.call("rewind", json!({"botId": bot, "entryId": two, "folder": true})).await;
    assert_eq!(done["text"], "two WRITE b.txt", "the message goes back to the message box");
    assert_eq!(done["folder"], "restored");
    assert!(!folder.join("b.txt").exists(), "what its turn wrote is gone");
    assert!(folder.join("a.txt").exists(), "what came before stays");
    let left = texts(&chat(&host, &bot).await);
    assert!(left.iter().any(|t| t.starts_with("one")), "{left:?}");
    assert!(!left.iter().any(|t| t.contains("two")), "the message and its reply are taken back: {left:?}");

    host.reply(&bot, "three").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "the next message starts a new session");
    let prompt = host.prompts(&bot).pop().expect("a prompt");
    assert!(prompt.contains("rewound"), "{prompt}");
    assert!(prompt.contains("one WRITE a.txt") && !prompt.contains("two WRITE"), "{prompt}");

    // A second rewind to a message that is gone is refused.
    let refused = host.refused("rewind", json!({"botId": bot, "entryId": two})).await;
    assert!(refused.contains("taken back"), "{refused}");
}

#[tokio::test]
async fn a_rewind_stops_the_running_turn_first() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Holds", "rewind_agent.py", "").await;
    host.reply(&bot, "one").await;
    host.call("send", json!({"botId": bot, "text": "two HOLD", "clientNonce": "n-two"})).await;
    common::eventually("the turn runs", Duration::from_secs(30), async || {
        host.prompts(&bot).iter().any(|p| p.contains("HOLD"))
    })
    .await;
    host.call("send", json!({"botId": bot, "text": "three waits", "clientNonce": "n-three"})).await;
    let two = message(&host, &bot, "two").await;
    let done = host.call("rewind", json!({"botId": bot, "entryId": two})).await;
    assert_eq!(done["text"], "two HOLD");
    assert_eq!(done["folder"], "kept");
    assert!(!host.requests(&bot, "session/cancel").is_empty(), "the turn was stopped");
    let left = texts(&chat(&host, &bot).await);
    assert!(!left.iter().any(|t| t.contains("two") || t.contains("three")), "{left:?}");
    // The message that waited never goes out.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!host.prompts(&bot).iter().any(|p| p.contains("three waits")));
}
