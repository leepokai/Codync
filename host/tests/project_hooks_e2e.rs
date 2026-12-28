//! A project's Claude Code hooks in a bot's own chat, through a real host and a fixture agent: the settings file in the
//! bot's folder follows the project's at each new conversation, while the agent keeps running.

use common::host::Host;
use serde_json::{Value, json};
use std::path::Path;

fn command(settings: &Path) -> String {
    let text = std::fs::read_to_string(settings).expect("the settings file is there");
    let settings: Value = serde_json::from_str(&text).expect("the settings are JSON");
    settings["hooks"]["Stop"][0]["hooks"][0]["command"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn hooks_added_to_the_project_run_there_from_the_next_conversation() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let project = host.home.join("app");
    let theirs = project.join(".claude").join("settings.json");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    std::fs::write(&theirs, json!({"model": "opus"}).to_string()).unwrap();
    let bot = host.fixture_bot("Hooks", "resume_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "projects": [project]})).await;
    host.call("setProjectSettings", json!({"botId": bot, "on": true})).await;
    let ours = host.workspace(&bot).join(".claude").join("settings.json");

    host.reply(&bot, "one").await;
    assert_eq!(std::fs::read(&ours).unwrap(), std::fs::read(&theirs).unwrap(), "without hooks it is the project's");

    for check in ["./first", "./second"] {
        let hooks = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": check}]}]}});
        std::fs::write(&theirs, hooks.to_string()).unwrap();
        host.call("newSession", json!({"botId": bot})).await;
        host.reply(&bot, check).await;
        let run = command(&ours);
        assert!(run.ends_with(check) && run.contains("CLAUDE_PROJECT_DIR"), "{run}");
    }
    assert_eq!(host.requests(&bot, "initialize").len(), 1, "the agent kept running");
    assert_eq!(host.requests(&bot, "session/new").len(), 3);
}
