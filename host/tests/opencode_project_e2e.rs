//! A provider that a project's own `opencode.jsonc` sets up, where OpenCode's guide tells people to add one (#1690): the
//! chat's OpenCode has it once the chat uses the project's settings, and until then the chat says why it doesn't.
#![cfg(unix)]

use common::host::Host;
use common::steer::entries;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;

/// The example of the guide, trailing commas and all.
const GUIDE: &str = r#"{
  "providers": {
    "company": {
      "settings": { "baseURL": "https://gateway.example.com/v1" }, // ours
      "models": { "coder": { "modelID": "upstream/coder-v2" }, },
    },
  },
}
"#;

/// A host whose `opencode` lists `current-a` and the models of the `opencode.jsonc` in the folder it works in.
async fn opencode_host() -> Host {
    let bin = std::env::temp_dir().join(format!("codync-opencode-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&bin).expect("create the test folder");
    let opencode = bin.join("opencode");
    let agent = common::fixture_command("refusing_model_agent.py", "");
    std::fs::write(&opencode, format!("#!/bin/sh\nexec {agent}\n")).expect("write the test file");
    std::fs::set_permissions(&opencode, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
    Host::start_with(&[
        (common::PATH_FIRST, bin.as_os_str()),
        // The `opencode` of the computer it runs on, or one it could download, never answers in its place.
        ("CODYNC_REFUSE_REAL_AGENTS", bin.join("refused.log").as_os_str()),
    ])
    .await
}

/// The texts of `bot`'s chat that `kind` entries hold.
async fn texts(host: &Host, bot: &str, kind: &str) -> Vec<String> {
    let entries = entries(host, bot).await;
    let of_kind = entries.iter().filter(|e| e["kind"] == kind);
    of_kind.filter_map(|e| e["data"]["text"].as_str().map(str::to_owned)).collect()
}

#[tokio::test]
async fn a_projects_own_provider_reaches_the_chat_once_it_uses_the_projects_settings() {
    let host = opencode_host().await;
    let project = host.home.join("app");
    std::fs::create_dir_all(&project).expect("create the test folder");
    std::fs::write(project.join("opencode.jsonc"), GUIDE).expect("write the test file");
    let bot = json!({"name": "Coder", "backend": "opencode", "model": "company/coder", "projects": [project],
        "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let offer = texts(&host, &bot, "notice").await.concat();
    assert!(offer.contains("app has its own agent settings: opencode.jsonc."), "the chat offers to use them: {offer}");

    host.reply(&bot, "Hello").await;
    assert_eq!(texts(&host, &bot, "agent").await, ["on current-a"]);
    let notices = texts(&host, &bot, "notice").await.concat();
    assert!(notices.contains("the project app sets it up in its own agent settings"), "{notices}");
    let shown = common::bot(&host.snapshot().await, &bot).clone();
    assert_eq!(shown["model"], Value::Null, "the model it runs on is the one shown");

    host.call("setProjectSettings", json!({"botId": bot, "on": true, "via": "offer"})).await;
    host.call("updateBot", json!({"id": bot, "model": "company/coder"})).await;
    host.reply(&bot, "Hello").await;
    assert_eq!(texts(&host, &bot, "agent").await, ["on current-a", "on company/coder"]);
}
