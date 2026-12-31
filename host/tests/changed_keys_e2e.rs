//! Keys the user changes while a bot's agent runs with the old ones, through a real host whose Gemini CLI is a scripted
//! agent named after the key it was started with: "<key> answered".

#![cfg(unix)]
use common::host::Host;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;

const KEY: &str = "GEMINI_API_KEY";
/// A variable of Gemini CLI that is no login key: a login profile's process takes the one saved for the agent.
const PROJECT: &str = "GOOGLE_CLOUD_PROJECT";

async fn host() -> Host {
    host_naming(KEY).await
}

/// A host whose scripted agent is named after the variable `named` it was started with.
async fn host_naming(named: &str) -> Host {
    let data = std::env::temp_dir().join(format!("codync-keys-{}", uuid::Uuid::new_v4()));
    let bin = data.join("bin");
    std::fs::create_dir_all(&bin).expect("create the test folder");
    let gemini = bin.join("gemini");
    let agent = common::fixture_command("relay_agent.py", &format!("\"${named}\""));
    std::fs::write(&gemini, format!("#!/bin/sh\nexec {agent}\n")).expect("write the scripted agent");
    std::fs::set_permissions(&gemini, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
    Host::start_in(data, &[(common::PATH_FIRST, bin.as_os_str())]).await
}

/// A bot on `login` of Gemini CLI (none: its default login).
async fn bot_on(host: &Host, login: Option<&str>) -> String {
    let bot = json!({"name": "Keyed", "backend": "gemini", "loginProfile": login, "connectors": [], "notify": false});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot answers the new bot").to_owned()
}

/// A new API key login of Gemini CLI with `key`.
async fn login_with(host: &Host, key: &str) -> String {
    let added = host.call("addLoginProfile", json!({"backend": "gemini", "kind": "apiKey"})).await;
    let login = added["loginProfile"]["id"].as_str().expect("addLoginProfile answers the new one").to_owned();
    edit_key(host, &login, key).await;
    login
}

/// *Edit keys* on `login`.
async fn edit_key(host: &Host, login: &str, key: &str) {
    host.call("setLoginProfileKeys", json!({"loginProfile": login, "vars": {KEY: key}})).await;
}

/// What `bot` answers to `text`.
async fn answer(host: &Host, bot: &str, text: &str) -> String {
    host.reply(bot, text).await;
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("history lists entries");
    let reply = entries.iter().rfind(|e| e["kind"] == "agent" && e["data"]["final"] == true).expect("the bot replied");
    reply["data"]["text"].as_str().expect("a reply has text").to_owned()
}

/// The session each `method` request named, of those the agent started with `key` got in `bot`'s folder.
fn sessions(host: &Host, bot: &str, key: &str, method: &str) -> Vec<Value> {
    let requests = host.log(bot, &format!("{key}.jsonl")).into_iter().filter(|r| r["method"] == method);
    requests.map(|r| r["params"]["sessionId"].clone()).collect()
}

#[tokio::test]
async fn a_key_edited_in_a_login_profile_reaches_the_agent_running_on_it() {
    let host = host().await;
    let login = login_with(&host, "old").await;
    let bot = bot_on(&host, Some(&login)).await;
    assert_eq!(answer(&host, &bot, "Which key do you have?").await, "old answered");

    edit_key(&host, &login, "new").await;
    assert_eq!(answer(&host, &bot, "And now?").await, "new answered");
    assert_eq!(sessions(&host, &bot, "new", "session/resume"), ["old-s1"], "the same conversation goes on");
}

#[tokio::test]
async fn a_key_saved_again_for_an_agent_reaches_the_one_running_on_its_default_login() {
    let host = host().await;
    host.call("setAgentEnv", json!({"backend": "gemini", "vars": {KEY: "old"}})).await;
    let bot = bot_on(&host, None).await;
    assert_eq!(answer(&host, &bot, "Which key do you have?").await, "old answered");

    host.call("setAgentEnv", json!({"backend": "gemini", "vars": {KEY: "new"}})).await;
    assert_eq!(answer(&host, &bot, "And now?").await, "new answered");
    assert_eq!(sessions(&host, &bot, "new", "session/resume"), ["old-s1"], "the same conversation goes on");
}

#[tokio::test]
async fn a_key_edited_in_one_login_profile_leaves_the_agent_on_another_running() {
    let host = host().await;
    let (edited, other) = (login_with(&host, "old").await, login_with(&host, "other").await);
    let bot = bot_on(&host, Some(&other)).await;
    assert_eq!(answer(&host, &bot, "Which key do you have?").await, "other answered");

    edit_key(&host, &edited, "new").await;
    assert_eq!(answer(&host, &bot, "And now?").await, "other answered");
    assert_eq!(sessions(&host, &bot, "other", "initialize").len(), 1, "the same agent process");
}

#[tokio::test]
async fn a_variable_saved_for_an_agent_reaches_the_one_running_on_a_login_profile() {
    let host = host_naming(PROJECT).await;
    host.call("setAgentEnv", json!({"backend": "gemini", "vars": {PROJECT: "old"}})).await;
    let login = login_with(&host, "key").await;
    let bot = bot_on(&host, Some(&login)).await;
    assert_eq!(answer(&host, &bot, "Which project do you have?").await, "old answered");

    host.call("setAgentEnv", json!({"backend": "gemini", "vars": {PROJECT: "new"}})).await;
    assert_eq!(answer(&host, &bot, "And now?").await, "new answered");
}
