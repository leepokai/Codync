//! Generated file publication through real ACP/MCP and authenticated HTTP.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;

struct Host {
    child: Child,
    home: PathBuf,
    base: String,
    token: String,
}

impl Drop for Host {
    fn drop(&mut self) {
        common::stop(&mut self.child);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Host {
    async fn start() -> Self {
        let home = std::env::temp_dir().join(format!("codync-files-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).expect("create the test folder");
        let (child, base) = common::serve(&home).await;
        let mut host = Self { child, home, base, token: String::new() };
        std::fs::read_to_string(host.home.join("token")).expect("read the file").trim().clone_into(&mut host.token);
        host
    }

    async fn restart(&mut self) {
        common::stop(&mut self.child);
        (self.child, self.base) = common::serve(&self.home).await;
    }

    async fn call(&self, method: &str, body: Value) -> Value {
        let response_result = reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            // As long as `common::host`'s: on a busy machine (parallel tests) `createBot` alone can take over 10 s.
            .timeout(Duration::from_mins(2))
            .send()
            .await;
        let response = response_result.expect("the request reaches the server");
        let status = response.status();
        let decoded = response.json().await;
        let value: Value = decoded.expect("the response is JSON");
        assert!(status.is_success(), "{method}: {value}");
        value
    }
}

/// The bot's history once `expected_files` files are in it with their reply, and the turn is over: a host stopped after
/// the reply shows but before the turn's end is saved resumes it, and the agent shares its files again.
async fn ready(host: &Host, bot: &str, expected_files: usize) -> Vec<Value> {
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let history = host.call("history", json!({"botId": bot})).await;
            let entries = history["entries"].as_array().expect("entries is a list");
            let files = entries.iter().filter(|e| e["data"]["files"].is_array()).count();
            if files == expected_files
                && entries.iter().any(|e| e["data"]["text"] == "The files are ready." && e["data"]["final"] == true)
                && common::bot(&common::snapshot(&host.base, &host.token).await, bot)["status"] == "idle"
            {
                return entries.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.expect("eventually returned only once it was found")
}

#[tokio::test]
async fn publishes_all_types_with_final_text_and_survives_restart_workspace_changes_and_replies() {
    use base64::Engine as _;
    let mut host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_agent.py");
    let created = host.call("createBot", json!({"name":"Files", "backend":"custom", "command":common::python_agent(&agent), "connectors":[], "notify":false})).await;
    let bot = created["bot"]["id"].as_str().unwrap();
    let cwd = common::folder(&host.home, "Files");
    let data = [0, 255, 128, 17].repeat(150_000);
    for (name, bytes) in [
        ("binary.dat", data.clone()),
        (".hidden", vec![13]),
        ("empty", vec![]),
        ("report.pdf", b"%PDF-example".to_vec()),
    ] {
        std::fs::write(cwd.join(name), bytes).unwrap();
    }
    let root = host.call("send", json!({"botId":bot,"text":"share-files"})).await;
    let entries = ready(&host, bot, 4).await;
    let file_entry = entries.iter().find(|e| e["data"]["files"][0]["name"] == "binary.dat").unwrap();
    let entry_id = file_entry["id"].as_str().unwrap();
    let file_id = file_entry["data"]["files"][0]["id"].as_str().unwrap();
    std::fs::remove_file(cwd.join("binary.dat")).unwrap();
    host.restart().await;
    let mut received = Vec::new();
    while received.len() < data.len() {
        let response =
            host.call("readFile", json!({"entryId":entry_id,"fileId":file_id,"offset":received.len()})).await;
        assert_eq!(response["size"], data.len());
        let bytes = base64::engine::general_purpose::STANDARD.decode(response["data"].as_str().unwrap()).unwrap();
        received.extend(bytes);
    }
    assert_eq!(received, data);
    let response_result = reqwest::Client::new()
        .post(format!("{}/api/readFile", host.base))
        .json(&json!({"entryId":entry_id,"fileId":file_id,"offset":0}))
        .send()
        .await;
    let response = response_result.unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    for body in [
        json!({"entryId":root["entry"]["id"],"fileId":file_id,"offset":0}),
        json!({"entryId":entry_id,"fileId":"../escape","offset":0}),
        json!({"entryId":entry_id,"fileId":file_id,"offset":-1}),
        json!({"entryId":entry_id,"fileId":file_id,"offset":data.len()+1}),
    ] {
        let response_result = reqwest::Client::new()
            .post(format!("{}/api/readFile", host.base))
            .bearer_auth(&host.token)
            .json(&body)
            .send()
            .await;
        let response = response_result.unwrap();
        assert!(!response.status().is_success());
    }
    std::fs::write(cwd.join("binary.dat"), &data).unwrap();
    host.call("send", json!({"botId":bot,"text":"share-files resumed"})).await;
    ready(&host, bot, 8).await;
    assert!(cwd.join("resumed").exists());
    let asked =
        host.call("send", json!({"botId":bot,"text":"share-files in a reply", "replyTo":root["entry"]["id"]})).await;
    let entries = ready(&host, bot, 12).await;
    let file = entries.iter().rfind(|e| e["data"]["files"].is_array()).unwrap();
    // The agent's `reply_to` quotes the message above its file card (issue #402).
    let quote = json!({"id": asked["entry"]["id"], "author": "user", "text": "share-files in a reply"});
    assert_eq!(file["data"]["replyTo"], quote);
    host.call("readFile", json!({"entryId":file["id"],"fileId":file["data"]["files"][0]["id"],"offset":0})).await;
    let mut updated = created["bot"].clone();
    updated["cwd"] = host.home.to_string_lossy().into();
    host.call("updateBot", updated).await;
    host.call("readFile", json!({"entryId":entry_id,"fileId":file_id,"offset":0})).await;
    host.call("deleteBot", json!({"botId":bot})).await;
    let response_result = reqwest::Client::new()
        .post(format!("{}/api/readFile", host.base))
        .bearer_auth(&host.token)
        .json(&json!({"entryId":entry_id,"fileId":file_id,"offset":0}))
        .send()
        .await;
    let response = response_result.unwrap();
    assert!(!response.status().is_success());
}

#[tokio::test]
async fn rejects_invalid_sources_without_a_file_entry() {
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_agent.py");
    let created = host.call("createBot", json!({"name":"Errors", "backend":"custom", "command":common::python_agent(&agent), "connectors":[], "notify":false})).await;
    let bot = created["bot"]["id"].as_str().unwrap();
    let cwd = common::folder(&host.home, "Errors");
    let large = std::fs::File::create(cwd.join("oversized")).unwrap();
    large.set_len(100 * 1024 * 1024 + 1).unwrap();
    host.call("send", json!({"botId":bot,"text":"invalid-files"})).await;
    ready(&host, bot, 0).await;
    let results: Value = serde_json::from_slice(&std::fs::read(cwd.join("file-results.json")).unwrap()).unwrap();
    assert!(results.as_array().unwrap().iter().all(|r| r["isError"] == true));
}

async fn rejected(path: &std::path::Path) {
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            // A file that doesn't parse yet is still being written by the agent.
            if let Ok(data) = std::fs::read(path)
                && let Ok(results) = serde_json::from_slice::<Value>(&data)
            {
                assert!(
                    results.as_array().expect("a list").iter().all(|result| result["isError"] == true
                        && result["content"][0]["text"]
                            .as_str()
                            .expect("text is a string")
                            .contains("isn't available in a routine's run")),
                    "{results}"
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.expect("eventually returned only once it was found");
}

/// A bot's chat in a group shares files as in its own chat: they land in the room, signed by the bot, quoting the
/// message they answer, and the apps read them from there.
#[tokio::test]
async fn a_group_chat_shares_files_in_the_room() {
    use base64::Engine as _;
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_agent.py");
    let created = host.call("createBot", json!({"name":"Member", "backend":"custom", "command":common::python_agent(&agent), "connectors":[], "notify":false})).await;
    let bot = created["bot"]["id"].as_str().unwrap();
    let cwd = common::folder(&host.home, "Member");
    for name in ["binary.dat", ".hidden", "empty", "report.pdf"] {
        std::fs::write(cwd.join(name), name).unwrap();
    }
    let group = host.call("createBot", json!({"name":"Group", "kind":"group", "members":[bot]})).await;
    let group = group["bot"]["id"].as_str().unwrap();
    host.call("send", json!({"botId":group,"text":"share-files in a reply"})).await;
    let entries = ready(&host, group, 4).await;
    let asked = entries.iter().find(|e| e["kind"] == "user").expect("the user's message");
    let shared: Vec<&Value> = entries.iter().filter(|e| e["data"]["files"].is_array()).collect();
    for entry in &shared {
        assert_eq!(entry["data"]["author"], bot, "signed by the bot: {entry}");
        assert_eq!(entry["data"]["replyTo"]["id"], asked["id"], "quotes the message it answers: {entry}");
    }
    let report = shared.iter().find(|e| e["data"]["files"][0]["name"] == "report.pdf").expect("report.pdf");
    let read = host
        .call("readFile", json!({"entryId":report["id"],"fileId":report["data"]["files"][0]["id"],"offset":0}))
        .await;
    let data = base64::engine::general_purpose::STANDARD.decode(read["data"].as_str().unwrap()).unwrap();
    assert_eq!(read["size"], data.len(), "the apps read a room's file");
    let own = host.call("history", json!({"botId":bot})).await;
    assert!(
        own["entries"].as_array().unwrap().iter().all(|entry| entry["data"]["files"].is_null()),
        "not in its own chat"
    );
}

#[tokio::test]
async fn routine_runs_cannot_publish_files() {
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_agent.py");
    let created = host.call("createBot", json!({"name":"Recipient", "backend":"custom", "command":common::python_agent(&agent), "connectors":[], "notify":false})).await;
    let bot = created["bot"]["id"].as_str().unwrap();
    let results_path = common::folder(&host.home, "Recipient").join("file-results.json");
    let routine = host
        .call(
            "saveRoutine",
            json!({"botId":bot,"name":"Files","instruction":"share-files","triggers":[{"type":"webhook"}]}),
        )
        .await;
    host.call("runRoutine", json!({"botId":bot,"id":routine["routine"]["id"]})).await;
    rejected(&results_path).await;
}

#[tokio::test]
async fn a_voice_note_goes_inside_its_message() {
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_agent.py");
    let created = host.call("createBot", json!({"name":"Speaker", "backend":"custom", "command":common::python_agent(&agent), "connectors":[], "notify":false})).await;
    let bot = created["bot"]["id"].as_str().unwrap();
    let cwd = common::folder(&host.home, "Speaker");
    std::fs::write(cwd.join("note.m4a"), b"\0\0\0\x18ftypM4A voice").unwrap();
    std::fs::write(cwd.join("report.pdf"), b"%PDF-example").unwrap();
    let asked = host.call("send", json!({"botId":bot,"text":"spoken"})).await;
    let entries = spoken(&host, bot).await;
    let shared: Vec<_> = entries.iter().filter(|e| e["data"]["files"].is_array()).collect();
    assert_eq!(shared.len(), 1, "{entries:?}");
    let message = &shared[0]["data"];
    assert_eq!((message["text"].as_str(), message["voiceNote"].as_bool()), (Some("Here is the **plan**."), Some(true)));
    assert_eq!((&message["files"][0]["name"], &message["files"][0]["playsInChat"]), (&json!("note.m4a"), &json!(true)));
    assert_eq!(message["replyTo"], json!({"id": asked["entry"]["id"], "author": "user", "text": "spoken"}));
    // The voice note's message is the turn's reply: what the agent wrote as its reply stays in the trace.
    assert!(entries.iter().all(|e| e["data"]["text"] != "The files are ready." || e["data"]["final"] != true));
}

/// The bot's history once its `spoken` turn settled: its voice message saved, the bot idle.
async fn spoken(host: &Host, bot: &str) -> Vec<Value> {
    let results = common::folder(&host.home, "Speaker").join("file-results.json");
    let waited = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let sync = common::snapshot(&host.base, &host.token).await;
            let idle = sync["bots"]
                .as_array()
                .expect("bots is a list")
                .iter()
                .any(|b| b["id"] == bot && b["status"] == "idle");
            let history = host.call("history", json!({"botId": bot})).await;
            let entries = history["entries"].as_array().expect("entries is a list");
            if idle && results.exists() && entries.iter().any(|e| e["data"]["voiceNote"] == true) {
                return entries.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    let entries = waited.expect("eventually returned only once it was found");
    let results: Value = serde_json::from_slice(&std::fs::read(&results).expect("read the file")).expect("valid JSON");
    assert_eq!(results[0]["content"][0]["text"], r#"{"sent":true}"#, "{results}");
    assert_eq!(results[1]["isError"], true, "only a voice note goes with a message: {results}");
    entries
}

#[tokio::test]
async fn files_only_turns_finish_without_duplicate_text_and_input_uploads_still_work() {
    use base64::Engine as _;
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_agent.py");
    let created = host.call("createBot", json!({"name":"Files only", "backend":"custom", "command":common::python_agent(&agent), "connectors":[], "notify":false})).await;
    let bot = created["bot"]["id"].as_str().unwrap();
    for name in ["binary.dat", ".hidden", "empty", "report.pdf"] {
        std::fs::write(common::folder(&host.home, "Files only").join(name), []).unwrap();
    }
    let upload_id = uuid::Uuid::new_v4().to_string();
    host.call(
        "upload",
        json!({"botId":bot,"uploadId":upload_id,"name":"input.txt","offset":0,"data":"aGVsbG8=","done":true}),
    )
    .await;
    let sent = host.call("send", json!({"botId":bot,"text":"files-only","attachments":[upload_id]})).await;
    assert_eq!(sent["entry"]["data"]["attachments"][0]["id"], upload_id);
    let response = host.call("readUpload", json!({"botId":bot,"uploadId":upload_id,"offset":0})).await;
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(response["data"].as_str().unwrap()).unwrap(), b"hello");
    let waited = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let history = host.call("history", json!({"botId":bot})).await;
            let final_entries: Vec<_> = history["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
                .collect();
            let sync = common::snapshot(&host.base, &host.token).await;
            if final_entries.len() == 4
                && sync["bots"].as_array().unwrap().iter().any(|b| b["id"] == bot && b["status"] == "idle")
            {
                assert!(final_entries.iter().all(|e| e["data"]["files"].is_array()));
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    waited.unwrap();
}

/// A bot's launch folder (its Claude Code's in the Codync sandbox) goes with it; an id no bot has names no folder.
#[tokio::test]
async fn a_delete_removes_the_folders_of_a_bot_there_was_only() {
    let host = Host::start().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/file_agent.py");
    let created = host.call("createBot", json!({"name":"Goes", "backend":"custom", "command":common::python_agent(&agent), "connectors":[], "notify":false})).await;
    let bot = created["bot"]["id"].as_str().unwrap();
    let launch = host.home.join("launch");
    let (own, other) = (launch.join(bot), launch.join("other"));
    for folder in [&own, &other] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("instructions.md"), "text").unwrap();
    }
    let elsewhere = host.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    for id in ["", ".", "..", "other", "../elsewhere", &elsewhere.to_string_lossy()] {
        host.call("deleteBot", json!({"botId":id})).await;
    }
    host.call("deleteBot", json!({"botId":bot})).await;
    // Deleted last, so what the others would have removed is gone by then too.
    common::eventually("the bot's folder goes", Duration::from_secs(20), async || !own.exists()).await;
    assert!(other.join("instructions.md").exists() && elsewhere.exists() && host.home.join("codync.db").exists());
}
