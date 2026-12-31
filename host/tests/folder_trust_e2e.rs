//! Cursor refuses a folder it doesn't trust ("Workspace Trust Required", cursor-agent 2026.12.15): the chat asks the
//! user on a card, Not now leaves the bot stopped and the next message asks again, Trust starts it with Cursor's own
//! `--trust` and sends the message again, and the folder stays trusted. The probe folder, Codync's own and empty, is
//! trusted without asking.

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::time::{Duration, Instant};

/// A stand-in `cursor-agent` (`tests/fixtures/trust_agent.py`) in `bin`.
fn write_cursor(bin: &Path) {
    std::fs::create_dir_all(bin).expect("create the test folder");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/trust_agent.py");
    let script = format!("#!/bin/sh\nexec {} -X utf8 -u '{}' \"$@\"\n", common::python(), fixture.display());
    let file = bin.join("cursor-agent");
    std::fs::write(&file, script).expect("write the stand-in");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("make it executable");
}

/// The newest entry of `bot`'s chat that `found` picks, within 30 s.
async fn wait_for(host: &Host, bot: &str, what: &str, found: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let history = host.call("history", json!({"botId": bot})).await;
        if let Some(e) = history["entries"].as_array().expect("entries is a list").iter().rev().find(|e| found(e)) {
            return e.clone();
        }
        assert!(Instant::now() < deadline, "no {what}: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn trust_cards(history: &Value) -> Vec<Value> {
    let entries = history["entries"].as_array().expect("entries is a list");
    entries.iter().filter(|e| e["data"]["connectionRequest"]["kind"] == "folderTrust").cloned().collect()
}

fn launches(folder: &Path) -> Vec<String> {
    std::fs::read_to_string(folder.join("trust.launches")).unwrap_or_default().lines().map(str::to_owned).collect()
}

#[tokio::test]
async fn cursor_asks_before_trusting_a_folder_and_remembers_the_answer() {
    let root = std::env::temp_dir().join(format!("codync-folder-trust-{}", uuid::Uuid::new_v4()));
    let bin = root.join("bin");
    write_cursor(&bin);
    let host = Host::start_with(&[(common::PATH_FIRST, bin.as_os_str())]).await;
    let bot = json!({"name": "Cursed", "backend": "cursor", "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let folder = host.home.join("bots").join(&bot).join("workspace");

    // The first message: Cursor refuses the folder, and the chat asks, holding the message.
    host.call("send", json!({"botId": bot, "text": "Hello", "clientNonce": "n1"})).await;
    let card = wait_for(&host, &bot, "trust card", |e| e["data"]["connectionRequest"]["kind"] == "folderTrust").await;
    let request = &card["data"]["connectionRequest"];
    assert_eq!((request["backend"].as_str(), request["status"].as_str()), (Some("cursor"), Some("pending")));
    let real = dunce::canonicalize(&folder).expect("the bot's folder");
    assert_eq!(request["folder"], json!(real), "the card names the folder");
    assert_eq!(request["entryIds"].as_array().map(Vec::len), Some(1), "it holds the message");
    assert!(card["data"]["text"].as_str().unwrap().contains(".cursor settings"), "{card}");
    assert_eq!(launches(&folder), ["plain"], "never trusted without the user");

    // Not now: the card says so, the bot stops with the reason.
    let declined = host.call("answerFolderTrust", json!({"entryId": card["id"], "trust": false})).await;
    assert_eq!(declined["entry"]["data"]["connectionRequest"]["status"], "declined");
    let stopped = wait_for(&host, &bot, "stop notice", |e| {
        e["data"]["style"] == "error" && e["data"]["text"].as_str().is_some_and(|t| t.contains("didn't trust"))
    })
    .await;
    assert!(stopped["data"]["text"].as_str().unwrap().contains("Your next message asks again"));

    // The next message asks again, on a new card.
    host.call("send", json!({"botId": bot, "text": "Again", "clientNonce": "n2"})).await;
    let again = wait_for(&host, &bot, "a second card", |e| {
        e["data"]["connectionRequest"]["kind"] == "folderTrust" && e["data"]["connectionRequest"]["status"] == "pending"
    })
    .await;
    assert_ne!(again["id"], card["id"]);

    // Trust: Cursor starts again with its own flag, and the held message gets its answer.
    let trusted = host.call("answerFolderTrust", json!({"entryId": again["id"], "trust": true})).await;
    assert_eq!(trusted["entry"]["data"]["connectionRequest"]["status"], "ready");
    let reply = wait_for(&host, &bot, "reply", |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(reply["data"]["text"], "cursor answered");
    assert_eq!(launches(&folder).last().map(String::as_str), Some("trust"));

    // Remembered: the next message asks nothing.
    host.reply(&bot, "Thanks").await;
    assert_eq!(trust_cards(&host.call("history", json!({"botId": bot})).await).len(), 2, "no third card");

    // The probe folder is Codync's own and empty: its probe starts trusted without a card.
    host.call("agentModels", json!({"backend": "cursor"})).await;
    let probe = host.home.join("probe");
    assert!(!launches(&probe).is_empty(), "the probe ran in {}", probe.display());
    assert!(launches(&probe).iter().all(|l| l == "trust"), "{:?}", launches(&probe));

    drop(host);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_workflow_folder_trust_request_is_visible_in_the_bots_chat() {
    let root = std::env::temp_dir().join(format!("codync-workflow-trust-{}", uuid::Uuid::new_v4()));
    let bin = root.join("bin");
    write_cursor(&bin);
    let host = Host::start_with(&[(common::PATH_FIRST, bin.as_os_str())]).await;
    let bot = host.call("createBot", json!({"name":"Reader","backend":"cursor","connectors":[],"notify":false})).await;
    let id = bot["bot"]["id"].as_str().unwrap();
    let script = r#"export const meta = {name:"Trust"}
return await agent("Read", {bot:"BOT",required:true});"#
        .replace("BOT", id);
    let made = host.call("createWorkflow", json!({"title":"Trust","script":script})).await;
    host.call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":"trust"})).await;
    let card =
        wait_for(&host, id, "workflow trust card", |e| e["data"]["connectionRequest"]["kind"] == "folderTrust").await;
    assert_eq!(card["data"]["connectionRequest"]["status"], "pending");
    drop(host);
    std::fs::remove_dir_all(root).unwrap();
}
