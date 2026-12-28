//! What a waiting approval card holds of a long request, through a real host and a fixture agent.

use common::host::Host;
use serde_json::{Value, json};
use std::time::Duration;

#[tokio::test]
async fn a_waiting_card_holds_the_whole_command_and_change() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Notes", "long_request_agent.py", "1000").await;
    host.call("send", json!({"botId": bot, "text": "rebuild the notes", "clientNonce": "n-1"})).await;
    let mut card = Value::Null;
    common::eventually("the approval card waits", Duration::from_secs(30), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        let entries = history["entries"].as_array().expect("history lists entries");
        card = entries.iter().find(|e| e["kind"] == "permission").map_or(Value::Null, |e| e["data"].clone());
        card["status"] == "pending"
    })
    .await;
    assert!(card["command"].as_str().expect("a command").ends_with("echo last-command-line"));
    let patch = card["diffs"][0]["patch"].as_str().expect("a patch");
    assert_eq!((patch.lines().count(), patch.lines().last()), (1000, Some("+last-changed-line")));
    assert_eq!(card["arguments"], json!({"timeout": 90}));
    assert_eq!(card["summary"], json!({"kind": "note", "text": "Rebuild the sample notes"}));
    assert_eq!(card["detail"], "Rebuild the sample notes", "the agent's words, where older apps read them");
}

/// Two calls of one script ask on the script's own tool call: the first request says only the script, the second which
/// call it is. Each has a card of its own, answered by itself.
#[tokio::test]
async fn each_call_of_a_script_has_a_card_that_says_it_or_that_it_isnt_said() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Scripts", "script_call_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "run it", "clientNonce": "n-1"})).await;
    let mut cards = vec![];
    for answer in ["once", "reject"] {
        common::eventually("the next card waits", Duration::from_secs(30), async || {
            let history = host.call("history", json!({"botId": bot})).await;
            let entries = history["entries"].as_array().expect("history lists entries");
            // The card just answered may still read as pending: the answer is taken after the call returns.
            let card = entries.iter().find(|e| {
                let answered = cards.iter().any(|c: &Value| c["id"] == e["id"]);
                e["kind"] == "permission" && e["data"]["status"] == "pending" && !answered
            });
            cards.extend(card.cloned());
            card.is_some()
        })
        .await;
        let card = cards.last().expect("a card");
        host.call("respondPermission", json!({"entryId": card["id"], "optionId": answer})).await;
    }
    common::eventually("each answer went to its own call", Duration::from_secs(30), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        history["entries"].to_string().contains("Answered: once, reject")
    })
    .await;
    let (untold, told) = (&cards[0]["data"], &cards[1]["data"]);
    assert!(untold["note"].as_str().expect("a note").contains("doesn't say which action"));
    assert!(untold["arguments"]["code"].as_str().expect("the script").ends_with("return notes;"));
    assert_eq!((&told["command"], &told["note"]), (&json!("rm old-notes.txt"), &Value::Null));
    assert_eq!(told["arguments"], json!({}), "the script isn't what it asks about");
}

/// A request on a call of its own says neither its command nor the script, which only the script's running call had.
#[tokio::test]
async fn a_card_shows_the_whole_of_a_long_script_its_request_only_names() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Scripts", "script_call_agent.py", "").await;
    host.call("send", json!({"botId": bot, "text": "run the long script", "clientNonce": "n-1"})).await;
    let mut card = json!(null);
    common::eventually("the card waits", Duration::from_secs(30), async || {
        let history = host.call("history", json!({"botId": bot})).await;
        let entries = history["entries"].as_array().expect("history lists entries");
        card = entries.iter().find(|e| e["kind"] == "permission").cloned().unwrap_or_default();
        card.is_object()
    })
    .await;
    let code = card["data"]["arguments"]["code"].as_str().expect("the script");
    assert_eq!(code.matches("// a line of the script\n").count(), 100);
    assert!(code.ends_with("return notes;"), "to its end");
    assert!(!card["data"]["note"].as_str().expect("a note").contains("whole script"), "it is all there");
}
