//! Edit on a queued message (`recallQueued`) through a real host and a fixture agent: it comes back for the message box
//! with its files still on the computer, or the host says it is too late (sent, or Send now still waiting on the
//! agent) or gone.

use common::host::Host;
use common::steer::{gone, idle, queue_behind_a_turn, status, turn_running};
use common::{eventually, python_missing};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn a_recalled_message_comes_back_with_its_files_and_goes_again_by_their_ids() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Recalls", "steer_agent.py", "plain 5").await;
    let first = turn_running(&host, &bot).await;
    let upload = uuid::Uuid::new_v4().to_string();
    let chunk =
        json!({"botId": bot, "uploadId": upload, "name": "shot.png", "offset": 0, "data": "aGk=", "done": true});
    host.call("upload", chunk).await;
    let body = json!({"botId": bot, "text": "update the README", "attachments": [upload], "clientNonce": "n1"});
    let id = host.call("send", body).await["entry"]["id"].as_str().expect("an id").to_owned();

    let back = host.call("recallQueued", json!({"botId": bot, "entryId": id, "via": "key"})).await;
    assert_eq!(back["text"], "update the README");
    assert_eq!(back["attachments"][0]["id"], upload.as_str());
    assert_eq!(back["attachments"][0]["name"], "shot.png");
    assert!(back["refused"].is_null(), "{back}");
    assert!(gone(&host, &bot, &id).await, "the chat no longer lists it");
    let read = json!({"botId": bot, "uploadId": upload, "offset": 0});
    assert!(host.post("readUpload", &read).await.0, "its file stays for the message sent again");
    let again = host.call("recallQueued", json!({"botId": bot, "entryId": id})).await;
    assert_eq!(again["refused"], "gone");
    assert_eq!(host.call("recallQueued", json!({"botId": bot, "entryId": first})).await["refused"], "sent");
    let error = host.refused("recallQueued", json!({"botId": bot, "taskId": "nope", "entryId": id})).await;
    assert_eq!(error, "no such task", "a thread's message is named by its bot and task");

    // Sent again with the same file, by its id.
    let body = json!({"botId": bot, "text": "update the settings", "attachments": [upload], "clientNonce": "n2"});
    let sent = host.call("send", body).await["entry"].clone();
    assert_eq!(sent["data"]["attachments"][0]["id"], upload.as_str());
    eventually("both turns ran", Duration::from_secs(20), async || {
        status(&host, &bot, sent["id"].as_str().unwrap()).await == "sent" && idle(&host, &bot).await
    })
    .await;
    let prompts = host.requests(&bot, "session/prompt");
    assert!(prompts.iter().all(|p| !p.to_string().contains("README")), "the recalled words never went out");
    assert!(prompts.last().unwrap().to_string().contains("settings"));
}

#[tokio::test]
async fn a_message_with_the_agent_is_too_late_to_recall() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    // The agent answers a steer a second later, and takes the message.
    let bot = host.fixture_bot("Too late", "steer_agent.py", "steer 30 1").await;
    let (first, second) = queue_behind_a_turn(&host, &bot).await;
    assert_eq!(host.call("recallQueued", json!({"botId": bot, "entryId": first})).await["refused"], "sent");
    host.call("steer", json!({"botId": bot, "entryId": second})).await;
    let answer = host.call("recallQueued", json!({"botId": bot, "entryId": second})).await;
    assert_eq!(answer["refused"], "sending", "Send now still waits on the agent");
    assert_eq!(
        common::steer::entry(&host, &bot, &second).await["data"]["steering"],
        true,
        "its buttons wait meanwhile"
    );
    eventually("the agent took it", Duration::from_secs(20), async || status(&host, &bot, &second).await == "sent")
        .await;
    let answer = host.call("recallQueued", json!({"botId": bot, "entryId": second})).await;
    assert_eq!(answer["refused"], "sent");
    assert!(!gone(&host, &bot, &second).await, "the chat still shows it");
    host.call("stop", json!({"botId": bot})).await;
}
