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
