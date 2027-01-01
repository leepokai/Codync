//! Many logins of `OpenCode` in one bot's chain, each at its provider's limit, and a provider whose key a login lacks
//! (#1690), on the relay fixture standing in for `opencode`: it answers with the error `OpenCode` 2.x does, the
//! provider's words in its message and what failed only in `data.errorName` (docs/upstream-agents/opencode.md).
#![cfg(unix)]

use common::host::Host;
use common::steer::entries;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

/// A host whose `opencode` is the relay fixture named after its login: `own`, or what the login's `LOGIN` key says,
/// which is the key of provider `gateway` too. Each start is a line of `starts.txt` in the folder it works in.
async fn opencode_host() -> Host {
    let bin = std::env::temp_dir().join(format!("codync-opencode-{}", uuid::Uuid::new_v4()));
    let config = bin.join("config");
    std::fs::create_dir_all(config.join("opencode")).expect("create the test folder");
    let gateway = json!({"provider": {"gateway": {"options": {"apiKey": "{env:LOGIN}"}}}});
    std::fs::write(config.join("opencode/opencode.json"), gateway.to_string()).expect("write the test file");
    let opencode = bin.join("opencode");
    let relay = common::fixture_command("relay_agent.py", "\"${LOGIN:-own}\"");
    let script = format!("#!/bin/sh\necho \"${{LOGIN:-own}}\" >> starts.txt\nexec {relay}\n");
    std::fs::write(&opencode, script).expect("write the test file");
    std::fs::set_permissions(&opencode, std::fs::Permissions::from_mode(0o755)).expect("make the script executable");
    let refusals = bin.join("refused.log");
    Host::start_with(&[
        (common::PATH_FIRST, bin.as_os_str()),
        ("XDG_CONFIG_HOME", config.as_os_str()),
        // The `opencode` of the computer it runs on, or one it could download, never answers in its place.
        ("CODYNC_REFUSE_REAL_AGENTS", refusals.as_os_str()),
    ])
    .await
}

/// A step of a bot's chain on a new login of `OpenCode`, with a key of its own.
async fn login(host: &Host, name: &str) -> Value {
    let added = host.call("addLoginProfile", json!({"backend": "opencode", "kind": "apiKey"})).await;
    let id = &added["loginProfile"]["id"];
    host.call("setLoginProfileKeys", json!({"loginProfile": id, "vars": {"LOGIN": name}})).await;
    json!({"backend": "opencode", "loginProfile": id, "model": "gateway/glm"})
}

/// A chain of one step, on another agent.
fn standin() -> Value {
    json!([{"backend": "codex", "command": common::fixture_command("relay_agent.py", "standin")}])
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

/// Every prompt to `name`'s fixture in `bot`'s folder fails with the JSON-RPC `error`.
fn fails_with(host: &Host, bot: &str, name: &str, error: &Value) {
    std::fs::write(host.workspace(bot).join(format!("{name}.error.json")), error.to_string())
        .expect("write the test file");
}

/// What `OpenCode` answers when a provider refuses the key it got, or that it got none.
fn refused() -> Value {
    json!({"code": -32000, "message": "Authentication required: provider authentication required"})
}

async fn resting(host: &Host, bot: &str) -> Vec<Value> {
    common::bot(&host.snapshot().await, bot)["resting"].as_array().expect("resting is a list").clone()
}

/// What `bot` answers to `text`.
async fn answer(host: &Host, bot: &str, text: &str) -> Value {
    host.reply(bot, text).await;
    let entries = entries(host, bot).await;
    let said = entries.iter().rfind(|e| e["kind"] == "agent" && e["data"]["final"] == true).expect("a reply");
    said["data"]["text"].clone()
}

/// How `bot`'s chat says that its answer to `text` failed.
async fn failure(host: &Host, bot: &str, text: &str) -> String {
    let failures = async || {
        let entries = entries(host, bot).await;
        entries.into_iter().filter(|e| e["data"]["style"] == "error").collect::<Vec<_>>()
    };
    let before = failures().await.len();
    host.call("send", json!({"botId": bot, "text": text})).await;
    common::eventually("the failure", Duration::from_secs(30), async || failures().await.len() > before).await;
    failures().await.last().expect("a failure")["data"]["text"].as_str().expect("text is a string").to_owned()
}

#[tokio::test]
async fn twenty_logins_at_their_limit_are_each_tried_once_in_order() {
    let host = opencode_host().await;
    let names: Vec<String> = (1..=20).map(|n| format!("login{n}")).collect();
    let mut fallbacks = Vec::new();
    for name in &names {
        fallbacks.push(login(&host, name).await);
    }
    let bot = create(&host, "gateway/glm", fallbacks.into()).await;
    let chain: Vec<&str> = std::iter::once("own").chain(names.iter().map(String::as_str)).collect();
    for name in &chain[..20] {
        fails(&host, &bot, name, "provider.quota", 429);
    }

    assert_eq!(answer(&host, &bot, "Fix the login tests").await, "login20 answered");
    let starts = std::fs::read_to_string(host.workspace(&bot).join("starts.txt")).expect("OpenCode was started");
    assert_eq!(starts.lines().collect::<Vec<_>>(), chain, "every login once, in the order of the list");
    let resting = resting(&host, &bot).await;
    assert_eq!(resting.len(), 20, "each login rests by itself: {resting:?}");
    assert!(resting.iter().all(|r| r["reason"] == "usageLimit"), "{resting:?}");
}

/// One login of `OpenCode` runs models of many providers: one of them being used up, busy or unpaid says nothing of the
/// others.
#[tokio::test]
async fn a_providers_limit_moves_its_own_bot_on_and_leaves_the_bots_on_other_providers() {
    let host = opencode_host().await;
    let other = create(&host, "other/mini", standin()).await;
    for (kind, status, reason) in [
        ("provider.quota", 429, "usageLimit"),
        ("provider.quota", 402, "outOfCredits"),
        ("provider.rate-limit", 429, "rateLimited"),
        ("provider.internal", 503, "overloaded"),
    ] {
        let model = format!("gateway/{reason}");
        let bot = create(&host, &model, standin()).await;
        fails(&host, &bot, "own", kind, status);
        assert_eq!(answer(&host, &bot, "Hello").await, "standin answered", "{kind} {status}");
        let resting = resting(&host, &bot).await;
        let own = resting.iter().find(|r| r["model"] == model.as_str()).expect("the bot's model rests");
        assert_eq!(own["reason"], reason, "{kind} {status}");
        assert!(resting.iter().all(|r| r["model"].is_string()), "the login itself doesn't rest: {resting:?}");

        assert_eq!(answer(&host, &other, "Hello").await, "own answered", "after {kind} {status} elsewhere");
    }
}

/// A model that answers again is at its limit no more, for every bot on it.
#[tokio::test]
async fn a_model_that_answers_again_rests_no_more() {
    let host = opencode_host().await;
    let alone = create(&host, "gateway/glm", json!([])).await;
    let other = create(&host, "gateway/glm", standin()).await;
    fails(&host, &alone, "own", "provider.quota", 429);
    host.call("send", json!({"botId": alone, "text": "Hello", "clientNonce": "limited"})).await;
    common::eventually("the used-up model rests", Duration::from_secs(30), async || {
        !resting(&host, &alone).await.is_empty()
    })
    .await;
    std::fs::remove_file(host.workspace(&alone).join("own.error.json")).expect("the quota is back");

    assert_eq!(answer(&host, &alone, "Hello again").await, "own answered");
    assert_eq!(resting(&host, &alone).await, Vec::<Value>::new());
    assert_eq!(answer(&host, &other, "Hello").await, "own answered", "a bot with a fallback doesn't pass it over");
}

/// The user asks for a resting model again: the chat runs on it, not on its fallback.
#[tokio::test]
async fn a_pick_of_a_resting_model_runs_it() {
    let host = opencode_host().await;
    let limited = create(&host, "gateway/glm", standin()).await;
    fails(&host, &limited, "own", "provider.quota", 429);
    assert_eq!(answer(&host, &limited, "Hello").await, "standin answered");

    let bot = create(&host, "other/mini", standin()).await;
    let pick = json!({"botId": bot, "backend": "opencode", "loginProfile": null, "model": {"id": "gateway/glm"}});
    host.call("setChatModel", pick).await;
    assert_eq!(answer(&host, &bot, "Hello").await, "own answered");
}

/// Zen and Go run on `OpenCode`'s own account, so their limit is every such bot's.
#[tokio::test]
async fn a_limit_of_opencodes_own_plan_rests_the_login() {
    let host = opencode_host().await;
    let bot = create(&host, "opencode/big-pickle", standin()).await;
    fails(&host, &bot, "own", "provider.free-limit", 429);
    assert_eq!(answer(&host, &bot, "Hello").await, "standin answered");
    let resting = resting(&host, &bot).await;
    assert_eq!(resting.len(), 1, "{resting:?}");
    assert_eq!((&resting[0]["reason"], &resting[0]["model"]), (&json!("usageLimit"), &Value::Null), "{resting:?}");
}

/// `OpenCode` 1.x and its fork Kilo call every provider's error `APIError` (#1793): only the provider's words say what
/// failed. Where they blame nobody, the bot stays and its chat shows them.
#[tokio::test]
async fn a_providers_words_alone_move_the_bot_on() {
    let host = opencode_host().await;
    let unnamed = |words: &str| json!({"code": -32603, "message": words, "data": {"service": "session", "errorName": "APIError"}});
    for (words, reason) in [
        ("You exceeded your current quota, please check your plan and billing details.", "usageLimit"),
        ("Insufficient Balance", "outOfCredits"),
        ("The service may be temporarily overloaded, please try again later", "overloaded"),
    ] {
        let model = format!("gateway/{reason}");
        let bot = create(&host, &model, standin()).await;
        fails_with(&host, &bot, "own", &unnamed(words));
        assert_eq!(answer(&host, &bot, "Hello").await, "standin answered", "{words}");
        let resting = resting(&host, &bot).await;
        let own = resting.iter().find(|r| r["model"] == model.as_str()).expect("the bot's model rests");
        assert_eq!(own["reason"], reason, "{words}");
    }
    let bot = create(&host, "gateway/glm", standin()).await;
    fails_with(&host, &bot, "own", &unnamed("The answer couldn't be read"));
    let said = failure(&host, &bot, "Hello").await;
    assert!(said.contains("The answer couldn't be read"), "{said}");
    assert!(resting(&host, &bot).await.iter().all(|r| r["model"] != "gateway/glm"), "its model doesn't rest");
}

/// `OpenCode` can't reach the provider while the computer is online: the next login may have another address.
#[tokio::test]
async fn an_unreachable_provider_moves_the_bot_on() {
    let host = opencode_host().await;
    let bot = create(&host, "gateway/glm", json!([login(&host, "second").await])).await;
    let error = json!({"code": -32603, "message": "Can't reach gateway.example. Check the network connection.",
        "data": {"service": "session", "errorName": "provider.transport"}});
    std::fs::write(host.workspace(&bot).join("own.error.json"), error.to_string()).expect("write the test file");
    assert_eq!(answer(&host, &bot, "Hello").await, "second answered");
}

/// The provider has no such model: the next step answers, and neither the login nor another of its models rests.
#[tokio::test]
async fn a_model_its_provider_lacks_moves_the_bot_on_and_rests_nothing() {
    let host = opencode_host().await;
    let bot = create(&host, "gateway/glm-9", json!([login(&host, "second").await])).await;
    fails(&host, &bot, "own", "provider.invalid-request", 404);
    assert_eq!(answer(&host, &bot, "Hello").await, "second answered");
    assert_eq!(resting(&host, &bot).await, Vec::<Value>::new());
}

/// A key the user's config takes from a variable that only their terminal sets reaches no agent (#1690): the failure
/// names it. On a login that has one, the key itself is what's wrong.
#[tokio::test]
async fn a_refusal_names_the_variable_its_login_lacks() {
    let host = opencode_host().await;
    let bot = create(&host, "gateway/glm", json!([])).await;
    for name in ["own", "second"] {
        fails_with(&host, &bot, name, &refused());
    }
    let unset = failure(&host, &bot, "Hello").await;
    assert!(unset.contains("The request to the provider gateway failed.") && unset.contains(" LOGIN,"), "{unset}");

    let second = login(&host, "second").await;
    host.call("updateBot", json!({"id": bot, "loginProfile": second["loginProfile"]})).await;
    let wrong = failure(&host, &bot, "Hello").await;
    assert!(wrong.contains("The provider gateway refused the request.") && !wrong.contains("LOGIN"), "{wrong}");
}

/// The variable a failure names, added to the login while the agent that lacks it still runs: the next message goes out
/// with it, and isn't refused again for a key that is right.
#[tokio::test]
async fn the_named_variable_added_with_edit_keys_answers_the_next_message() {
    let host = opencode_host().await;
    let added = host.call("addLoginProfile", json!({"backend": "opencode", "kind": "apiKey"})).await;
    let login = &added["loginProfile"]["id"];
    let set = async |keys: Value| {
        host.call("setLoginProfileKeys", json!({"loginProfile": login, "vars": keys})).await;
    };
    set(json!({"OTHER_KEY": "sk-1"})).await;
    let bot = create(&host, "gateway/glm", json!([])).await;
    host.call("updateBot", json!({"id": bot, "loginProfile": login})).await;
    fails_with(&host, &bot, "own", &refused());
    let unset = failure(&host, &bot, "Hello").await;
    assert!(unset.contains(" LOGIN,"), "{unset}");

    set(json!({"LOGIN": "second"})).await;
    assert_eq!(answer(&host, &bot, "And now?").await, "second answered");
}

/// `OpenCode`'s Claude Agent runs Claude Code, and a sign-in to `OpenCode` doesn't sign that in: the chat keeps the words
/// that say what does, instead of asking to sign in to `OpenCode`, and a bot with a next step moves on.
#[tokio::test]
async fn claude_code_signed_out_inside_opencode_says_so_and_moves_the_bot_on() {
    let host = opencode_host().await;
    let alone = create(&host, "claude-agent/opus", json!([])).await;
    let with_next = create(&host, "claude-agent/sonnet", standin()).await;
    let words = "Internal error: Claude Code is not logged in. Run `claude auth login` in a terminal.";
    let signed_out =
        json!({"code": -32603, "message": words, "data": {"service": "session", "errorName": "provider.unknown"}});
    for bot in [&alone, &with_next] {
        fails_with(&host, bot, "own", &signed_out);
    }
    let failure = failure(&host, &alone, "Hello").await;
    assert!(failure.contains("Claude Code is not logged in. Run `claude auth login`"), "{failure}");
    assert_eq!(answer(&host, &with_next, "Hello").await, "standin answered");
}

/// `OpenCode` opens a session on the model any session of the login used last, and may name it once more while the host
/// puts the session on the bot's own: the failure is still that of the bot's provider.
#[tokio::test]
async fn a_refusal_names_the_bots_provider_whatever_model_its_session_opened_on() {
    let host = opencode_host().await;
    let bot = create(&host, "gateway/glm", json!([])).await;
    std::fs::write(host.workspace(&bot).join("own.models"), "other/mini gateway/glm").expect("write the test file");
    fails_with(&host, &bot, "own", &refused());
    let failure = failure(&host, &bot, "Hello").await;
    assert!(failure.contains("The request to the provider gateway failed."), "{failure}");
}
