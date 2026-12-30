//! Many logins of `OpenCode` in one bot's chain, each at its provider's limit (#1690), on the relay fixture standing in
//! for `opencode`: it answers with the error `OpenCode` 2.x does, the provider's words in its message and what failed
//! only in `data.errorName` (docs/upstream-agents/opencode.md).
#![cfg(unix)]

use common::host::Host;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;

/// A host whose `opencode` is the relay fixture named after its login: `own`, or what the login's `LOGIN` key says. Each
/// start is a line of `starts.txt` in the folder it works in.
async fn opencode_host() -> Host {
    let bin = std::env::temp_dir().join(format!("codync-opencode-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&bin).expect("create the test folder");
    let opencode = bin.join("opencode");
    let relay = common::fixture_command("relay_agent.py", "\"${LOGIN:-own}\"");
    let script = format!("#!/bin/sh\necho \"${{LOGIN:-own}}\" >> starts.txt\nexec {relay}\n");
    std::fs::write(&opencode, script).expect("write the test file");
    std::fs::set_permissions(&opencode, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
    let refusals = bin.join("refused.log");
    Host::start_with(&[
        (common::PATH_FIRST, bin.as_os_str()),
        // The `opencode` of the computer it runs on, or one it could download, never answers in its place.
        ("CODYNC_REFUSE_REAL_AGENTS", refusals.as_os_str()),
    ])
    .await
}

/// A new login of `OpenCode`, with a key of its own.
async fn login(host: &Host, name: &str) -> String {
    let added = host.call("addLoginProfile", json!({"backend": "opencode", "kind": "apiKey"})).await;
    let id = added["loginProfile"]["id"].as_str().expect("id is a string").to_owned();
    host.call("setLoginProfileKeys", json!({"loginProfile": id, "vars": {"LOGIN": name}})).await;
    id
}

async fn create(host: &Host, model: &str, fallbacks: Value) -> String {
    let bot = json!({"name": "Relay", "backend": "opencode", "model": model, "connectors": [], "notify": false,
        "fallbacks": fallbacks});
    host.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
}

/// Every prompt to `name`'s fixture in `bot`'s folder fails as `kind`, with the provider's own words.
fn fails(host: &Host, bot: &str, name: &str, kind: &str, status: u16) {
    let code = if kind == "provider.quota" { -32003 } else { -32603 };
    let error = json!({"code": code, "message": "Please check your plan and billing details.",
        "data": {"service": "session", "errorName": kind, "status": status}});
    std::fs::write(host.workspace(bot).join(format!("{name}.error.json")), error.to_string())
        .expect("write the test file");
}

async fn resting(host: &Host, bot: &str) -> Vec<Value> {
    common::bot(&host.snapshot().await, bot)["resting"].as_array().expect("resting is a list").clone()
}

/// The newest reply in `bot`'s chat.
async fn reply(host: &Host, bot: &str) -> Value {
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let said = entries.iter().rfind(|e| e["kind"] == "agent" && e["data"]["final"] == true).expect("a reply");
    said["data"]["text"].clone()
}

#[tokio::test]
async fn twenty_logins_at_their_limit_are_each_tried_once_in_order() {
    let host = opencode_host().await;
    let names: Vec<String> = (1..=20).map(|n| format!("login{n}")).collect();
    let mut fallbacks = Vec::new();
    for name in &names {
        let id = login(&host, name).await;
        fallbacks.push(json!({"backend": "opencode", "loginProfile": id, "model": "gateway/glm"}));
    }
    let bot = create(&host, "gateway/glm", fallbacks.into()).await;
    for name in std::iter::once("own").chain(names.iter().map(String::as_str)).take(20) {
        fails(&host, &bot, name, "provider.quota", 429);
    }

    host.reply(&bot, "Fix the login tests").await;
    assert_eq!(reply(&host, &bot).await, "login20 answered");
    let starts = std::fs::read_to_string(host.workspace(&bot).join("starts.txt")).expect("OpenCode was started");
    let tried: Vec<&str> = starts.lines().collect();
    let chain: Vec<&str> = std::iter::once("own").chain(names.iter().map(String::as_str)).collect();
    assert_eq!(tried, chain, "every login once, in the order of the list");
    let resting = resting(&host, &bot).await;
    assert_eq!(resting.len(), 20, "each login rests by itself: {resting:?}");
    assert!(resting.iter().all(|r| r["reason"] == "usageLimit"), "{resting:?}");
}

/// One login of `OpenCode` runs models of many providers: one of them being used up, busy or unpaid says nothing of the
/// others.
#[tokio::test]
async fn a_providers_limit_moves_its_own_bot_on_and_leaves_the_bots_on_other_providers() {
    let host = opencode_host().await;
    let standin = json!([{"backend": "codex", "command": common::fixture_command("relay_agent.py", "standin")}]);
    let other = create(&host, "other/mini", standin.clone()).await;
    for (kind, status, reason) in [
        ("provider.quota", 429, "usageLimit"),
        ("provider.quota", 402, "outOfCredits"),
        ("provider.rate-limit", 429, "rateLimited"),
        ("provider.internal", 503, "overloaded"),
    ] {
        let model = format!("gateway/{reason}");
        let bot = create(&host, &model, standin.clone()).await;
        fails(&host, &bot, "own", kind, status);
        host.reply(&bot, "Hello").await;
        assert_eq!(reply(&host, &bot).await, "standin answered", "{kind} {status}");
        let resting = resting(&host, &bot).await;
        let own = resting.iter().find(|r| r["model"] == model.as_str()).expect("the bot's model rests");
        assert_eq!(own["reason"], reason, "{kind} {status}");
        assert!(resting.iter().all(|r| r["model"].is_string()), "the login itself doesn't rest: {resting:?}");

        host.reply(&other, "Hello").await;
        assert_eq!(reply(&host, &other).await, "own answered", "after {kind} {status} elsewhere");
    }
}

/// Zen and Go run on `OpenCode`'s own account, so their limit is every such bot's.
#[tokio::test]
async fn a_limit_of_opencodes_own_plan_rests_the_login() {
    let host = opencode_host().await;
    let standin = json!([{"backend": "codex", "command": common::fixture_command("relay_agent.py", "standin")}]);
    let bot = create(&host, "opencode/big-pickle", standin).await;
    fails(&host, &bot, "own", "provider.free-limit", 429);
    host.reply(&bot, "Hello").await;
    assert_eq!(reply(&host, &bot).await, "standin answered");
    let resting = resting(&host, &bot).await;
    assert_eq!(resting.len(), 1, "{resting:?}");
    assert_eq!((&resting[0]["reason"], &resting[0]["model"]), (&json!("usageLimit"), &Value::Null), "{resting:?}");
}

/// `OpenCode` can't reach the provider while the computer is online: the next login may have another address.
#[tokio::test]
async fn an_unreachable_provider_moves_the_bot_on() {
    let host = opencode_host().await;
    let second = login(&host, "second").await;
    let bot =
        create(&host, "gateway/glm", json!([{"backend": "opencode", "loginProfile": second, "model": "gateway/glm"}]))
            .await;
    let error = json!({"code": -32603, "message": "Can't reach gateway.example. Check the network connection.",
        "data": {"service": "session", "errorName": "provider.transport"}});
    std::fs::write(host.workspace(&bot).join("own.error.json"), error.to_string()).expect("write the test file");
    host.reply(&bot, "Hello").await;
    assert_eq!(reply(&host, &bot).await, "second answered");
}

/// The provider has no such model: the next step answers, and neither the login nor another of its models rests.
#[tokio::test]
async fn a_model_its_provider_lacks_moves_the_bot_on_and_rests_nothing() {
    let host = opencode_host().await;
    let second = login(&host, "second").await;
    let bot = create(
        &host,
        "gateway/glm-9",
        json!([{"backend": "opencode", "loginProfile": second, "model": "gateway/glm"}]),
    )
    .await;
    fails(&host, &bot, "own", "provider.invalid-request", 404);
    host.reply(&bot, "Hello").await;
    assert_eq!(reply(&host, &bot).await, "second answered");
    assert_eq!(resting(&host, &bot).await, Vec::<Value>::new());
}
