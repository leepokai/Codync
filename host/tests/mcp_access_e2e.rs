//! Outside apps driving threads over MCP (docs/features/mcp-access.md), against a real host and its local API
//! `agentCall` (what `codync-host mcp network --token` calls), with a scripted ACP agent: an app given every bot
//! starts a thread, waits on it, reads it, writes to it and stops another; a retry with the same request id starts
//! or sends nothing more; a narrowed call can't write; a revoked token stops at once.

use common::host::Host;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn call(token: &str, name: &str, arguments: Value) -> Value {
    let agent = json!({"kind": "codex", "session": "mcp-e2e", "process": "1-e2e", "cwd": "/work"});
    let mut body = json!({"agent": agent, "name": name, "mcpToken": token});
    body["arguments"] = arguments;
    body
}

/// The bot's task `id` on the wire, once `check` holds for it.
async fn task(host: &Host, bot: &str, id: &str, check: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let snapshot = host.snapshot().await;
        let row = snapshot["bots"]
            .as_array()
            .expect("bots is a list")
            .iter()
            .find(|b| b["id"] == bot)
            .expect("the bot is in the snapshot");
        let found = row["work"].as_array().expect("work is a list").iter().find(|t| t["id"] == id && check(t)).cloned();
        if let Some(found) = found {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting on task {id}: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Gives an app access as the desktop app and the terminal UI do (the host's defaults: every bot, threads without
/// one too) at `access`.
async fn app(host: &Host, label: &str, access: &str) -> (String, Value) {
    let made = host.call("mcpClientCreate", json!({"label": label, "access": access})).await;
    let token = made["token"].as_str().expect("token is a string").to_owned();
    assert!(token.starts_with("cdy_mcp_"), "{made}");
    assert_eq!(made["command"], format!("CODYNC_MCP_TOKEN={token} codync-host mcp network"));
    (token, made["client"].clone())
}

fn with(thread: &Value, more: Value) -> Value {
    let mut args = thread.clone();
    let Value::Object(more) = more else { panic!("arguments are an object") };
    args.as_object_mut().expect("an object").extend(more);
    args
}

#[tokio::test]
async fn an_app_at_ask_starts_follows_and_writes_to_a_thread_that_runs_no_freer_than_ask() {
    let host = Host::start().await;
    // An agent with modes, so an Ask thread runs in one that asks (`modes::sync_mode_under`).
    let bot = host.fixture_bot("Mika", "mode_agent.py", "").await;
    let (token, _) = app(&host, "Editor", "ask").await;
    let listed = host.call("mcpClients", json!({})).await;
    assert!(!listed.to_string().contains(&token), "the token is shown once, never listed");
    let tool = async |name: &str, arguments: Value| host.call("agentCall", call(&token, name, arguments)).await;
    let refused = async |name: &str, arguments: Value| host.refused("agentCall", call(&token, name, arguments)).await;

    // It starts a thread on the bot; the same request id again returns that thread.
    let launch = json!({"message": "Fix the build", "botId": bot, "clientRequestId": "r1"});
    let launched = tool("thread_launch", launch.clone()).await;
    assert_eq!(launched["replayed"], false, "{launched}");
    let thread = launched["thread"].clone();
    let id = thread["taskId"].as_str().unwrap().to_owned();
    let again = tool("thread_launch", launch).await;
    assert_eq!((&again["thread"], &again["replayed"]), (&thread, &json!(true)));

    // It waits for it to end, then reads it: it ran in a mode that asks, never Full access.
    let ended = tool("thread_wait", with(&thread, json!({"timeoutSecs": 30}))).await;
    assert_eq!(ended["status"], "done", "{ended}");
    let read = tool("thread_read", thread.clone()).await;
    assert_eq!((&read["thread"]["status"], &read["thread"]["startedBy"]), (&json!("done"), &json!("Editor")), "{read}");
    let row = task(&host, &bot, &id, |t| t["status"] == "done").await;
    assert_eq!((&row["startedBy"]["label"], &row["startedBy"]["level"]), (&json!("Editor"), &json!("ask")), "{row}");
    let result = row["result"].as_str().unwrap();
    assert!(result.starts_with("mode ") && !result.starts_with("mode agent-full-access"), "{result}");

    // A message to it is the app's, framed as such for the agent; the same request id sends nothing more (the
    // launch's id is another tool's: it sends).
    let send = with(&thread, json!({"message": "and the docs", "clientRequestId": "r1"}));
    let first = tool("thread_send", send.clone()).await;
    let second = tool("thread_send", send).await;
    assert!(first["replayed"] == false && first["entryId"].is_string(), "{first}");
    assert_eq!((&second["replayed"], &second["entryId"]), (&json!(true), &first["entryId"]), "{second}");
    let again =
        task(&host, &bot, &id, |t| t["status"] == "done" && t["result"].as_str().unwrap().contains("the docs")).await;
    let result = again["result"].as_str().unwrap();
    assert!(result.contains("A message from Editor, an outside app"), "{result}");
    let steps = tool("thread_read", with(&thread, json!({"view": "steps", "limit": 100}))).await;
    let written = steps.to_string().matches("and the docs").count();
    assert!(written >= 1, "{steps}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let after = tool("thread_read", with(&thread, json!({"view": "steps", "limit": 100}))).await;
    assert_eq!(after.to_string().matches("and the docs").count(), written, "sent once");

    // A call narrowed to reading can't write; nor can it ask for more than Ask.
    let narrowed = json!({"message": "x", "botId": bot, "accessLimit": "read"});
    assert!(refused("thread_launch", narrowed).await.contains("capability_denied"));
    let freer = json!({"message": "x", "botId": bot, "approval": "allow"});
    assert!(refused("thread_launch", freer).await.contains("mode_escalation_denied"));
}

#[tokio::test]
async fn an_app_with_full_access_stops_its_thread_and_a_revoked_token_stops_at_once() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Rin", "work_agent.py", "").await;
    // Full only once the computer's maximum allows it.
    let (token, client) = app(&host, "Runner", "allow").await;
    let tool = async |name: &str, arguments: Value| host.call("agentCall", call(&token, name, arguments)).await;
    let refused = async |name: &str, arguments: Value| host.refused("agentCall", call(&token, name, arguments)).await;

    let launched =
        tool("thread_launch", json!({"message": "Long one HOLD:two", "botId": bot, "approval": "allow"})).await;
    let thread = launched["thread"].clone();
    let id = thread["taskId"].as_str().unwrap().to_owned();
    task(&host, &bot, &id, |t| t["status"] == "working").await;
    let waited = tool("thread_wait", with(&thread, json!({"timeoutSecs": 1}))).await;
    assert_eq!((&waited["status"], &waited["timedOut"]), (&json!("working"), &json!(true)), "{waited}");
    assert!(waited["cursor"].is_string(), "{waited}");
    let listed = tool("thread_list", json!({})).await;
    assert_eq!(listed["threads"][0]["taskId"], json!(id), "{listed}");

    tool("thread_interrupt", thread.clone()).await;
    task(&host, &bot, &id, |t| t["status"] == "stopped").await;

    host.call("mcpClientRevoke", json!({"id": client["id"]})).await;
    assert!(refused("thread_list", json!({})).await.contains("revoked"));
}

#[tokio::test]
async fn an_apps_answer_to_a_choice_is_marked_as_the_apps_never_the_users_words() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Ada", "team_agent.py", "").await;
    // An agent with no modes runs only a thread that approves by itself.
    let (token, _) = app(&host, "Picker", "allow").await;
    let tool = async |name: &str, arguments: Value| host.call("agentCall", call(&token, name, arguments)).await;

    let launched =
        tool("thread_launch", json!({"message": "ASK Which?|Left|Right", "botId": bot, "approval": "allow"})).await;
    let thread = launched["thread"].clone();
    let id = thread["taskId"].as_str().unwrap().to_owned();
    // It waits until the thread needs someone: the bot's question.
    let mut waited = tool("thread_wait", with(&thread, json!({"timeoutSecs": 10}))).await;
    while waited["needsYou"].as_array().is_none_or(Vec::is_empty) {
        assert_eq!(waited["timedOut"], false, "no card: {waited}");
        waited = tool("thread_wait", with(&thread, json!({"timeoutSecs": 10, "cursor": waited["cursor"]}))).await;
    }
    let card = tool("thread_pending", thread.clone()).await["pending"][0].clone();
    // What the app writes in the thread is no answer of the user's, even when it names an option: the card stays open.
    tool("thread_send", with(&thread, json!({"message": "Left", "clientRequestId": "not-an-answer"}))).await;
    let still = tool("thread_pending", thread.clone()).await["pending"][0].clone();
    assert_eq!(still["requestId"], card["requestId"], "{still}");
    let answer = with(&thread, json!({"action": "answer", "requestId": card["requestId"], "option": "Right"}));
    assert_eq!(tool("thread_pending", answer).await["choice"], "Right");

    task(&host, &bot, &id, |t| t["status"] == "done").await;
    // A thread's card, and so the choice, is in its bot's chat.
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().unwrap();
    let said = entries.iter().find(|e| e["data"]["from"] == "decision").unwrap_or_else(|| panic!("{history}"));
    assert_eq!((&said["data"]["text"], &said["data"]["mcp"]["label"]), (&json!("Right"), &json!("Picker")), "{said}");
    assert_eq!(said["data"]["pasted"], json!(["Right"]), "memory never takes it as the user's own words");
}

#[tokio::test]
async fn a_bots_reply_still_alerts_while_a_threads_card_waits_in_its_chat() {
    let host = Host::start().await;
    // A bot that notifies, as a new bot does.
    let made = json!({"name": "Ada", "backend": "custom", "command": common::fixture_command("team_agent.py", "")});
    let bot = host.call("createBot", made).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let (token, _) = app(&host, "Picker", "allow").await;
    let tool = async |name: &str, arguments: Value| host.call("agentCall", call(&token, name, arguments)).await;
    let mut events = host.events().await;

    // The bot's own turn runs while its thread asks: the thread's card lands in the bot's chat, in that turn.
    host.call("send", json!({"botId": bot, "text": "BLOCK"})).await;
    common::eventually("the bot's turn runs", Duration::from_secs(20), async || {
        common::bot(&host.snapshot().await, &bot)["status"] == "working"
    })
    .await;
    let launch = json!({"message": "ASK Which?|Left|Right", "botId": bot, "approval": "allow"});
    let thread = tool("thread_launch", launch).await["thread"].clone();
    let mut waited = tool("thread_wait", with(&thread, json!({"timeoutSecs": 10}))).await;
    while waited["needsYou"].as_array().is_none_or(Vec::is_empty) {
        assert_eq!(waited["timedOut"], false, "no card: {waited}");
        waited = tool("thread_wait", with(&thread, json!({"timeoutSecs": 10, "cursor": waited["cursor"]}))).await;
    }

    // The bot's turn asked nothing itself: its end still says it is done.
    std::fs::write(host.workspace(&bot).join("release"), "").expect("release the bot's turn");
    let mut kinds = Vec::new();
    while !kinds.iter().any(|kind| kind == "done") {
        let Ok(Some(event)) = tokio::time::timeout(Duration::from_secs(10), events.recv()).await else { break };
        if event["type"] == "alert" {
            kinds.push(event["alert"]["kind"].as_str().expect("an alert names its kind").to_owned());
        }
    }
    assert_eq!(kinds, ["needsInput", "done"]);
}

/// A thread's login card waits in its bot's chat: the thread's turn still says the user is needed, at every level.
#[tokio::test]
async fn a_thread_that_asks_for_a_login_alerts_that_it_needs_the_user() {
    let host = Host::start().await;
    let made = json!({"name": "Ada", "backend": "custom", "command": common::fixture_command("team_agent.py", "")});
    let bot = host.call("createBot", made).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    let (token, _) = app(&host, "Picker", "allow").await;
    let mut events = host.events().await;
    let ask = r#"CONNECTORS request_login {"site": "example.com", "reason": "To read the board"}"#;
    let launch = json!({"message": ask, "botId": bot, "approval": "allow"});
    host.call("agentCall", call(&token, "thread_launch", launch)).await;
    let kind = loop {
        let event = tokio::time::timeout(Duration::from_secs(20), events.recv()).await;
        let event = event.expect("the thread's turn sends an alert").expect("events stay open");
        if event["type"] == "alert" {
            break event["alert"]["kind"].clone();
        }
    };
    assert_eq!(kind, "needsInput");
}

#[tokio::test]
async fn an_app_shown_without_its_own_row_shows_what_it_inherits_and_saving_it_back_never_widens_it() {
    let host = Host::start().await;
    let (_, client) = app(&host, "Editor", "auto").await;
    let id = client["id"].as_str().unwrap().to_owned();
    // Its own row gone, a row for every app denies it.
    host.call("setAccessRules", json!({"rows": [{"from": "app:*", "to": "*", "access": "deny"}]})).await;
    let view = host.call("networkStatus", json!({})).await;
    let apps = view["accessRules"].as_array().unwrap().iter().find(|g| g["kind"] == "app").unwrap().clone();
    let shown = apps["rows"].as_array().unwrap().iter().find(|r| r["from"] == format!("app:{id}")).unwrap().clone();
    assert_eq!(shown["access"], "deny", "{apps}");
    // An app saving the whole table as shown keeps it denied.
    let rows: Vec<Value> =
        view["accessRules"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap().clone()).collect();
    host.call("setAccessRules", json!({"rows": rows})).await;
    let listed = host.call("mcpClients", json!({})).await;
    let app = listed["clients"].as_array().unwrap().iter().find(|c| c["id"] == id.as_str()).unwrap().clone();
    assert_eq!(app["access"], "deny", "{app}");
}
