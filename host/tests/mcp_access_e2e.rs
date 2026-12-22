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

/// Gives an app access with `allThreads` so it can see and message other threads on the bot.
async fn app_all_threads(host: &Host, label: &str, access: &str) -> (String, Value) {
    let body = json!({"label": label, "access": access, "scopes": ["threads", "allThreads"]});
    let made = host.call("mcpClientCreate", body).await;
    let token = made["token"].as_str().expect("token is a string").to_owned();
    (token, made["client"].clone())
}

#[tokio::test]
async fn an_app_at_ask_messages_a_bypass_thread_under_min_and_later_turns_run_free() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "mode_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "mode": "agent-full-access"})).await;
    let (token, client) = app_all_threads(&host, "AppX", "ask").await;
    let client_id = client["id"].as_str().unwrap().to_owned();
    let tool = async |name: &str, arguments: Value| host.call("agentCall", call(&token, name, arguments)).await;

    // User opens a thread on the Bypass bot: its turn runs in Full access.
    let started = host.call("startThread", json!({"botId": bot, "text": "initial work"})).await;
    let id = started["taskId"].as_str().unwrap().to_owned();
    let row = task(&host, &bot, &id, |t| t["status"] == "done").await;
    let result = row["result"].as_str().unwrap();
    assert!(result.starts_with("mode agent-full-access"), "user's turn runs free: {result}");

    // App X at Ask sends a message into the Bypass thread: delivered under `min`, held to Ask (read-only).
    let thread = json!({"botId": bot, "taskId": id});
    let sent = tool("thread_send", with(&thread, json!({"message": "check staging"}))).await;
    let entry_id = sent["entryId"].as_str().unwrap().to_owned();
    let held_row = task(&host, &bot, &id, |t| {
        t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("check staging"))
    })
    .await;
    let held_result = held_row["result"].as_str().unwrap();
    assert!(held_result.starts_with("mode read-only"), "held to Ask: {held_result}");
    assert!(held_result.contains("A message from AppX, an outside app"), "framed as outside words: {held_result}");

    // The message entry carries App X's identity and Ask level for clients and restarts.
    let thread_id = held_row["thread"].as_str().unwrap().to_owned();
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": thread_id, "limit": 50})).await;
    let entry = entries["entries"].as_array().unwrap().iter().find(|e| e["id"] == entry_id).expect("saved entry");
    assert_eq!(entry["data"]["level"], "ask", "{entry}");
    assert_eq!(entry["data"]["held"], "ask", "the turn was lowered for it: {entry}");
    assert_eq!(entry["data"]["mcp"]["label"], "AppX", "{entry}");
    assert_eq!(entry["data"]["mcp"]["from"], format!("app:{client_id}"), "{entry}");

    // Next user turn on the same thread is back in Full access ("only that turn is held").
    host.call("send", json!({"botId": bot, "taskId": id, "text": "back to bypass"})).await;
    let free_row = task(&host, &bot, &id, |t| {
        t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("back to bypass"))
    })
    .await;
    let free_result = free_row["result"].as_str().unwrap();
    assert!(free_result.starts_with("mode agent-full-access"), "mode restored after held turn: {free_result}");
}

#[tokio::test]
async fn two_apps_on_a_real_host_message_each_other_under_min_and_read_is_refused() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "mode_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "mode": "agent-full-access"})).await;
    let (token_x, _) = app_all_threads(&host, "AppX", "ask").await;
    let (token_y, _) = app_all_threads(&host, "AppY", "allow").await;
    let (token_r, _) = app_all_threads(&host, "Reader", "read").await;
    let call_as = async |tok: &str, name: &str, args: Value| host.call("agentCall", call(tok, name, args)).await;

    // App Y launches a thread at Allow in Full access.
    let launch_y = json!({"message": "start y", "botId": bot, "approval": "allow", "mode": "agent-full-access"});
    let launched = call_as(&token_y, "thread_launch", launch_y).await;
    let y_thread = launched["thread"].clone();
    let y_id = y_thread["taskId"].as_str().unwrap().to_owned();
    let row = task(&host, &bot, &y_id, |t| t["status"] == "done").await;
    assert!(row["result"].as_str().unwrap().starts_with("mode agent-full-access"), "{row}");

    // App X (Ask) sends into App Y's thread: delivered under `min`, held to Ask (read-only).
    call_as(&token_x, "thread_send", with(&y_thread, json!({"message": "from x at ask"}))).await;
    let held = task(&host, &bot, &y_id, |t| {
        t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("from x at ask"))
    })
    .await;
    assert!(held["result"].as_str().unwrap().starts_with("mode read-only"), "{held}");

    // App Y writes to its own thread again: back in Full access.
    call_as(&token_y, "thread_send", with(&y_thread, json!({"message": "y resumes"}))).await;
    let free = task(&host, &bot, &y_id, |t| {
        t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("y resumes"))
    })
    .await;
    assert!(free["result"].as_str().unwrap().starts_with("mode agent-full-access"), "{free}");

    // Read-only app is refused.
    let refused =
        host.refused("agentCall", call(&token_r, "thread_send", with(&y_thread, json!({"message": "nope"})))).await;
    assert!(refused.contains("capability_denied"), "{refused}");
}

#[tokio::test]
async fn a_stricter_steer_waits_for_its_own_held_turn_whose_card_offers_no_always_allow() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes steer").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token_x, _) = app_all_threads(&host, "AppX", "ask").await;

    // User opens a thread in Bypass that holds mid-turn.
    let started = host.call("startThread", json!({"botId": bot, "text": "HOLD:free"})).await;
    let id = started["taskId"].as_str().unwrap().to_owned();
    let working = task(&host, &bot, &id, |t| t["status"] == "working").await;
    let thread_id = working["thread"].as_str().unwrap().to_owned();

    // Wait until the agent has actually received the first prompt before steering.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !host.workspace(&bot).join("prompts.jsonl").exists() {
        assert!(Instant::now() < deadline, "timed out waiting for prompt");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // App X at Ask tries to steer into the running Bypass turn: must wait, neither joining nor interrupting.
    let args = json!({"botId": bot, "taskId": id, "message": "PERMISSION PERM_ALWAYS", "mode": "steer"});
    host.call("agentCall", call(&token_x, "thread_send", args)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let still_working = task(&host, &bot, &id, |t| t["status"] == "working").await;
    assert_eq!(still_working["status"], "working");

    // Release the Bypass turn: it finishes without `joined`, then App X's message runs in its own held turn.
    std::fs::write(host.workspace(&bot).join("release-free"), "").expect("release");

    // Held turn asks for permission (NOT bypassed) and its card has no `allow_always`.
    let card = loop {
        assert!(Instant::now() < deadline, "timed out waiting for permission card");
        let history = host.call("history", json!({"botId": bot})).await;
        let found = history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "permission" && e["data"]["thread"]["id"] == thread_id)
            .cloned();
        if let Some(card) = found {
            break card;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let options = card["data"]["options"].as_array().unwrap();
    let kinds: Vec<&str> = options.iter().map(|o| o["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["allow_once"], "allow_always stripped from held turn card: {card}");
    assert_eq!(card["data"]["ceiling"], "ask", "{card}");

    // Approve once: the held turn completes, and the first Bypass turn never took X's message as joined.
    host.call("respondPermission", json!({"botId": bot, "entryId": card["id"], "optionId": "allow"})).await;
    let done = task(&host, &bot, &id, |t| t["status"] == "done").await;
    assert!(done["result"].as_str().unwrap().contains("approved"), "{done}");
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": thread_id, "limit": 50})).await;
    let text = entries.to_string();
    assert!(!text.contains("joined PERMISSION"), "Ask message never joined the Bypass turn: {text}");
}

#[tokio::test]
async fn an_agent_without_careful_modes_refuses_a_held_message_without_ending_the_task() {
    let host = Host::start().await;
    // `work_agent.py` without `--modes` advertises no session modes at all.
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let (token_x, _) = app_all_threads(&host, "AppX", "ask").await;

    let started = host.call("startThread", json!({"botId": bot, "text": "HOLD:nomode"})).await;
    let id = started["taskId"].as_str().unwrap().to_owned();
    task(&host, &bot, &id, |t| t["status"] == "working").await;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !host.workspace(&bot).join("prompts.jsonl").exists() {
        assert!(Instant::now() < deadline, "timed out waiting for prompt");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Session opened with no modes: App X's Ask message is refused pre-delivery (`cant_hold`), task keeps running.
    let args = json!({"botId": bot, "taskId": id, "message": "cannot hold"});
    let refused = host.refused("agentCall", call(&token_x, "thread_send", args)).await;
    assert!(refused.contains("cant_hold"), "{refused}");
    std::fs::write(host.workspace(&bot).join("release-nomode"), "").expect("release");
    let done = task(&host, &bot, &id, |t| t["status"] == "done").await;
    assert_eq!(done["status"], "done", "recipient's task went on and finished: {done}");
}

#[tokio::test]
async fn a_host_restart_mid_held_turn_resumes_held_and_the_next_turn_runs_free() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token_x, _) = app_all_threads(&host, "AppX", "ask").await;

    // User opens a thread on the Bypass bot and lets its first turn finish in Bypass.
    let started = host.call("startThread", json!({"botId": bot, "text": "initial"})).await;
    let id = started["taskId"].as_str().unwrap().to_owned();
    task(&host, &bot, &id, |t| t["status"] == "done").await;

    // App X at Ask sends a message that holds mid-turn.
    let args = json!({"botId": bot, "taskId": id, "message": "HOLD:cut"});
    host.call("agentCall", call(&token_x, "thread_send", args)).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    let prompts_path = host.workspace(&bot).join("prompts.jsonl");
    while !std::fs::read_to_string(&prompts_path).unwrap_or_default().contains("HOLD:cut") {
        assert!(Instant::now() < deadline, "timed out waiting for held prompt");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Record how many mode switches happened before the restart, then restart mid-turn.
    let modes_path = host.workspace(&bot).join("modes.jsonl");
    let before = std::fs::read_to_string(&modes_path).unwrap_or_default().lines().count();
    host.restart(|_| {}).await;

    // The interrupted held turn resumes and finishes under `default` (Ask), never `bypassPermissions`.
    let resumed = task(&host, &bot, &id, |t| {
        t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("Codync restarted"))
    })
    .await;
    assert_eq!(resumed["status"], "done", "{resumed}");
    let after_restart: Vec<Value> = std::fs::read_to_string(&modes_path)
        .unwrap_or_default()
        .lines()
        .skip(before)
        .map(|l| serde_json::from_str(l).expect("mode json"))
        .collect();
    assert!(
        after_restart.iter().any(|m| m["mode"] == "default")
            && !after_restart.iter().any(|m| m["mode"] == "bypassPermissions"),
        "resumed turn ran held to default, never bypassPermissions: {after_restart:?}"
    );

    // Next user turn on the same thread returns to `bypassPermissions`.
    let before_free = std::fs::read_to_string(&modes_path).unwrap_or_default().lines().count();
    host.call("send", json!({"botId": bot, "taskId": id, "text": "free again"})).await;
    task(&host, &bot, &id, |t| t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("free again")))
        .await;
    let after_free: Vec<Value> = std::fs::read_to_string(&modes_path)
        .unwrap_or_default()
        .lines()
        .skip(before_free)
        .map(|l| serde_json::from_str(l).expect("mode json"))
        .collect();
    assert!(
        after_free.iter().any(|m| m["mode"] == "bypassPermissions"),
        "later turn restored bypassPermissions: {after_free:?}"
    );
}

/// The capsules of threads' questions in the bot's chat.
async fn question_rows(host: &Host, bot: &str) -> Vec<Value> {
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list").iter();
    entries.map(|e| e["data"]["conversation"].clone()).filter(|c| c["lead"] == "asked").collect()
}

#[tokio::test]
async fn an_apps_thread_asks_the_chat_whose_side_is_held_to_the_app_and_the_chat_never() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token, _) = app(&host, "AppX", "ask").await;

    // X's thread at Ask asks its bot's chat, which answers it; the answer comes back to that thread.
    let launch = json!({"message": "CHATQ:which database?;", "botId": bot});
    let launched = host.call("agentCall", call(&token, "thread_launch", launch)).await;
    let id = launched["thread"]["taskId"].as_str().expect("a task id").to_owned();
    let done = task(&host, &bot, &id, |t| {
        t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("Chat: which database?"))
    })
    .await;
    assert_eq!(done["status"], "done", "{done}");

    // The bot's side of its conversation with the thread heard whose thread it is, in a turn held to Ask, and the chat
    // shows the question as the app's.
    let read = |file: &str| std::fs::read_to_string(host.workspace(&bot).join(file)).unwrap_or_default();
    let session_of = |words: &str| {
        let prompt = read("prompts.jsonl").lines().find(|l| l.contains(words)).map(str::to_owned);
        let prompt = prompt.unwrap_or_else(|| panic!("no prompt has {words}"));
        assert!(words != "thread_question" || prompt.contains("an outside app the user connected"), "{prompt}");
        serde_json::from_str::<Value>(&prompt).expect("json")["session"].clone()
    };
    let modes = |session: &Value| -> Vec<Value> {
        let all = read("modes.jsonl");
        let all = all.lines().map(|l| serde_json::from_str::<Value>(l).expect("json"));
        all.filter(|m| m["session"] == *session).map(|m| m["mode"].clone()).collect()
    };
    let side = session_of("thread_question");
    assert_eq!(modes(&side).last(), Some(&json!("default")), "the side's turn was held: {:?}", modes(&side));
    let rows = question_rows(&host, &bot).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["app"]["label"], "AppX", "{rows:?}");
    assert_eq!(rows[0]["status"], "completed", "{rows:?}");
    // The answer in the thread leads to the same conversation.
    let answer = told(&host, &bot, &done, "Chat: which database?").await;
    assert_eq!((&answer["conversation"]["id"], &answer["conversation"]["name"]), (&rows[0]["id"], &json!("Mika")));
    let snapshot = host.snapshot().await;
    let talk = snapshot["bots"].as_array().expect("a list").iter().find(|b| b["id"] == rows[0]["id"]);
    assert_eq!(talk.expect("their conversation")["conversation"]["level"], "ask", "what its capsule draws");

    // The bot's own chat was never held: the user's message there runs in the bot's own mode.
    host.reply(&bot, "hello").await;
    let chat = session_of("hello");
    assert_ne!(chat, side);
    let chat_modes = modes(&chat);
    assert_eq!(chat_modes.last(), Some(&json!("bypassPermissions")), "{chat_modes:?}");
    assert!(!chat_modes.contains(&json!("default")), "the chat was never held: {chat_modes:?}");
}

/// What `bot`'s thread of task `row` was told that says `words`: its entry's data.
async fn told(host: &Host, bot: &str, row: &Value, words: &str) -> Value {
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": row["thread"]})).await;
    let entries = entries["entries"].as_array().expect("entries is a list");
    let says =
        |e: &&Value| e["data"]["from"] == "host" && e["data"]["text"].as_str().is_some_and(|t| t.contains(words));
    entries.iter().find(says).expect("told")["data"].clone()
}

/// The conversation `bot` has with someone who isn't a bot here, by that one's name.
async fn conversation_with(host: &Host, bot: &str, name: &str) -> Option<Value> {
    let snapshot = host.snapshot().await;
    let bots = snapshot["bots"].as_array().expect("bots is a list");
    bots.iter().find(|b| b["conversation"]["peer"]["name"] == name && b["members"] == json!([bot])).cloned()
}

/// X's thread on Mika asks Bo as X: X's rule for Bo decides, not its rule for Mika, in X's own conversation with Bo,
/// whose turn is held to it. The answer comes back to the thread.
#[tokio::test]
async fn an_apps_thread_asks_another_bot_as_the_app_under_its_rule_for_that_bot() {
    let mut host = Host::start().await;
    let mika = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    let bo = host.fixture_bot("Bo", "work_agent.py", "modes").await;
    for bot in [&mika, &bo] {
        host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    }
    let (token, client) = app(&host, "AppX", "allow").await;
    let x = format!("app:{}", client["id"].as_str().expect("an id"));
    let rule = async |host: &Host, access: &str| {
        let rows = json!([{"from": x, "to": bo, "access": access}, {"from": x, "to": "*", "access": "auto"}]);
        host.call("setAccessRules", json!({"rows": rows})).await;
    };
    let launch = async |host: &Host, message: String| {
        let launched = host
            .call(
                "agentCall",
                call(&token, "thread_launch", json!({"message": message, "botId": mika, "approval": "auto"})),
            )
            .await;
        launched["thread"]["taskId"].as_str().expect("a task id").to_owned()
    };
    let result = async |host: &Host, id: &str, with: &str| {
        let has = |t: &Value| t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains(with));
        task(host, &mika, id, has).await["result"].as_str().expect("text").to_owned()
    };

    rule(&host, "ask").await;
    let id = launch(&host, format!("BOTQ:{bo} which database?;")).await;
    let heard = result(&host, &id, "Heard bot:").await;
    assert!(heard.contains("Request done"), "{heard}");
    let conversation = conversation_with(&host, &bo, "AppX").await.expect("X's own conversation with Bo");
    // The thread isn't a side of that conversation, and shows the answer as its capsule all the same.
    let row = task(&host, &mika, &id, |t| t["status"] == "done").await;
    let answer = told(&host, &mika, &row, "Request done").await;
    let link = &answer["conversation"];
    assert_eq!((&link["id"], &link["name"]), (&conversation["id"], &json!("Bo")), "{answer}");
    let snapshot = host.snapshot().await;
    let between = snapshot["bots"].as_array().expect("a list").iter().filter(|b| b["conversation"].is_object()).count();
    assert_eq!(between, 1, "nothing in a conversation of the two bots");
    let said = host.call("history", json!({"botId": conversation["id"]})).await;
    let asked = said["entries"].as_array().expect("a list").iter().find(|e| e["data"]["fromThread"].is_object());
    let from = &asked.expect("the request")["data"]["fromThread"];
    assert_eq!((&from["taskId"], &from["app"]["label"]), (&json!(id), &json!("AppX")), "{from}");
    let read = |file: &str| std::fs::read_to_string(host.workspace(&bo).join(file)).unwrap_or_default();
    // The mode Bo's side sessions (those asked something, not only handed conclusions) last switched to.
    let mode = || {
        let json = |l: &str| serde_json::from_str::<Value>(l).expect("json");
        let prompts = read("prompts.jsonl");
        let sides: Vec<Value> = prompts
            .lines()
            .map(json)
            .filter(|p| p["text"].as_str().is_some_and(|t| !t.contains("<conclusion from=")))
            .map(|p| p["session"].clone())
            .collect();
        let modes = read("modes.jsonl");
        modes.lines().rev().map(json).find(|m| sides.contains(&m["session"])).map(|m| m["mode"].clone())
    };
    assert_eq!(mode(), Some(json!("default")), "Bo's turn was held to X's rule for Bo, stricter than Mika's");
    assert!(read("prompts.jsonl").contains("AppX, an outside app the user connected"));
    // And freer than X's rule for Mika, where the user said so.
    rule(&host, "allow").await;
    let id = launch(&host, format!("BOTQ:{bo} which cache?;")).await;
    result(&host, &id, "Heard bot:").await;
    assert_eq!(mode(), Some(json!("bypassPermissions")));
    // Held by the app itself, though no lower than its rule for Mika: that goes on to Bo.
    let args = json!({"message": format!("BOTQ:{bo} which queue?;"), "botId": mika, "approval": "auto",
        "accessLimit": "auto"});
    let launched = host.call("agentCall", call(&token, "thread_launch", args)).await;
    result(&host, launched["thread"]["taskId"].as_str().expect("a task id"), "Heard bot:").await;
    // The app's own limit is the floor of a conversation of its own, which holds every turn of Bo's side there.
    let snapshot = host.snapshot().await;
    let floored = snapshot["bots"]
        .as_array()
        .expect("a list")
        .iter()
        .any(|b| b["conversation"]["floor"] == "auto" && b["name"].as_str().is_some_and(|n| n.contains("AppX")));
    assert!(floored, "a conversation floored at the app's limit");
    assert_eq!(conversation["conversation"]["floor"], Value::Null, "the app's own talk with Bo keeps no floor");

    // Closed to X, Bo hears nothing; and the owner is addressed as coordinator.
    rule(&host, "read").await;
    // A word nothing else puts in Bo's prompts.
    let id = launch(&host, format!("BOTQ:{bo} quokka-417;")).await;
    let refused = result(&host, &id, "Refused:").await;
    assert!(refused.contains("access rules don't let this thread's app message Bo"), "{refused}");
    let id = launch(&host, format!("BOTQ:{mika} hello;")).await;
    let own = result(&host, &id, "Refused:").await;
    assert!(own.contains("your own bot") && own.contains("coordinator"), "{own}");
    assert!(!std::fs::read_to_string(host.workspace(&bo).join("prompts.jsonl")).expect("read").contains("quokka-417"));

    // A host restart cuts Bo's work off: the thread that waits for it hears so.
    rule(&host, "ask").await;
    let id = launch(&host, format!("BOTQ:{bo} PAUSE:never;")).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !std::fs::read_to_string(host.workspace(&bo).join("prompts.jsonl")).expect("read").contains("PAUSE:never") {
        assert!(Instant::now() < deadline, "Bo never took it up");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    task(&host, &mika, &id, |t| t["awaiting"] == "bot").await;
    host.restart(|_| {}).await;
    let cut = result(&host, &id, "Heard bot:").await;
    assert!(cut.contains("couldn't finish your send_message request"), "{cut}");
}

/// The modes of the session of `bot`'s agent that first heard `words`, in order.
fn session_modes(host: &Host, bot: &str, words: &str) -> Vec<String> {
    let lines = |file: &str| -> Vec<Value> {
        let text = std::fs::read_to_string(host.workspace(bot).join(file)).unwrap_or_default();
        text.lines().map(|l| serde_json::from_str(l).expect("json")).collect()
    };
    let heard = lines("prompts.jsonl").into_iter().find(|p| p["text"].as_str().is_some_and(|t| t.contains(words)));
    let session = heard.unwrap_or_else(|| panic!("no session heard {words}"))["session"].clone();
    let modes = lines("modes.jsonl").into_iter().filter(|m| m["session"] == session);
    modes.map(|m| m["mode"].as_str().expect("a mode").to_owned()).collect()
}

/// An app's thread at Ask tells a thread of the user's on a Bypass bot: the side session that answers it, a fork of that
/// thread's session, runs at Ask, and the thread itself goes on free, its conclusion read free too.
#[tokio::test]
async fn an_apps_thread_tells_a_bypass_thread_whose_side_session_alone_is_held() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token, _) = app_all_threads(&host, "AppX", "ask").await;
    let local = host.call("startThread", json!({"botId": bot, "text": "Local HOLD:local"})).await;
    let local = local["taskId"].as_str().expect("a task id").to_owned();
    task(&host, &bot, &local, |t| t["status"] == "working").await;
    let args = json!({"message": "PEERQ:Local;", "botId": bot});
    let asks = host.call("agentCall", call(&token, "thread_launch", args)).await["thread"].clone();
    let asked = |t: &Value| t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("Heard thread:"));
    task(&host, &bot, asks["taskId"].as_str().expect("a task id"), asked).await;
    std::fs::write(host.workspace(&bot).join("release-local"), "").expect("released");
    let heard = |t: &Value| t["status"] == "done" && t["result"] == "Heard thread: what will you change?";
    task(&host, &bot, &local, heard).await;
    let side = session_modes(&host, &bot, "<thread_message");
    assert_eq!(side.last().map(String::as_str), Some("default"), "its side session held to the app's Ask: {side:?}");
    let own = session_modes(&host, &bot, "Local HOLD:local");
    assert!(!own.is_empty() && own.iter().all(|m| m == "bypassPermissions"), "the thread itself never held: {own:?}");
}

/// Two apps' threads on one bot, and the user's rows between them: none lets messages through at the stricter level;
/// one that is closed stops that direction, its answers and the app's own `thread_send` too.
#[tokio::test]
async fn a_rule_between_two_apps_closes_one_direction_and_its_answers() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token_x, x) = app_all_threads(&host, "AppX", "ask").await;
    let (token_y, y) = app_all_threads(&host, "AppY", "allow").await;
    let [x, y] = [x, y].map(|app| format!("app:{}", app["id"].as_str().expect("an id")));
    let launch = async |token: &str, message: &str| {
        let args = json!({"message": message, "botId": bot});
        host.call("agentCall", call(token, "thread_launch", args)).await["thread"].clone()
    };
    let id = |thread: &Value| thread["taskId"].as_str().expect("a task id").to_owned();
    let result = async |thread: &Value, with: &str| {
        let has = |t: &Value| t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains(with));
        task(&host, &bot, &id(thread), has).await["result"].as_str().expect("text").to_owned()
    };
    let rule = async |from: &str, to: &str, access: &str| {
        let rows = json!([{"from": from, "to": to, "access": access}, {"from": x, "to": "*", "access": "ask"},
            {"from": y, "to": "*", "access": "allow"}]);
        host.call("setAccessRules", json!({"rows": rows})).await
    };

    // No row: X's thread tells Y's, whose side session answers it at Ask; Y reads the conclusion once its own turn
    // ends.
    let theirs = launch(&token_y, "HOLD:first").await;
    task(&host, &bot, &id(&theirs), |t| t["status"] == "working").await;
    let asks = launch(&token_x, "PEERQ:AppY;").await;
    result(&asks, "Heard thread: what will you change?").await;
    std::fs::write(host.workspace(&bot).join("release-first"), "").expect("released");
    result(&theirs, "Heard thread: what will you change?").await;
    let side = session_modes(&host, &bot, "<thread_message");
    assert_eq!(side.last().map(String::as_str), Some("default"), "Y's side session was held to Ask: {side:?}");

    // The apps see the row with both names, and which apps a new one can name.
    let view = rule(&y, &x, "deny").await;
    let groups = view["accessRules"].as_array().expect("groups");
    let apps = groups.iter().find(|g| g["kind"] == "app").expect("the apps");
    let row = apps["rows"].as_array().expect("rows").iter().find(|r| r["to"] == x.as_str()).expect("the row");
    assert_eq!((&row["label"], &row["toLabel"], &row["toKind"]), (&json!("AppY"), &json!("AppX"), &json!("app")));
    assert!(apps["targets"].as_array().expect("targets").contains(&json!({"id": y, "label": "AppY"})), "{apps}");

    // Y's way to X is closed: X can still tell Y's thread something.
    let theirs = launch(&token_y, "HOLD:second").await;
    task(&host, &bot, &id(&theirs), |t| t["status"] == "working").await;
    host.call("agentCall", call(&token_x, "thread_send", with(&theirs, json!({"message": "open this way"})))).await;

    // X's way to Y is closed: neither its thread nor the app itself writes there, or stops it.
    rule(&x, &y, "read").await;
    let refused = result(&launch(&token_x, "PEERQ:AppY;").await, "Refused:").await;
    assert!(refused.contains("closed messages from your app"), "{refused}");
    let send = call(&token_x, "thread_send", with(&theirs, json!({"message": "not this way"})));
    let refused = host.refused("agentCall", send).await;
    assert!(refused.contains("capability_denied"), "{refused}");
    let stop = host.refused("agentCall", call(&token_x, "thread_interrupt", theirs.clone())).await;
    assert!(stop.contains("mode_escalation_denied"), "{stop}");
    std::fs::write(host.workspace(&bot).join("release-second"), "").expect("released");
    result(&theirs, "open this way").await;

    // Nor does X answer a card of Y's thread.
    let theirs = launch(&token_y, "ASK").await;
    let pending =
        async || host.call("agentCall", call(&token_x, "thread_pending", theirs.clone())).await["pending"].clone();
    let mut cards = pending().await;
    for _ in 0..100 {
        if cards.get(0).is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        cards = pending().await;
    }
    let answer = json!({"action": "answer", "requestId": cards[0]["requestId"], "option": "A"});
    let refused = host.refused("agentCall", call(&token_x, "thread_pending", with(&theirs, answer))).await;
    assert!(refused.contains("mode_escalation_denied"), "{refused}");

    // Y at Allow, held to Ask by its row with X: its message in X's thread goes at Ask.
    rule(&y, &x, "ask").await;
    let args = with(&asks, json!({"message": "under the row"}));
    let entry = host.call("agentCall", call(&token_y, "thread_send", args)).await["entryId"].clone();
    let thread = task(&host, &bot, &id(&asks), |_| true).await["thread"].clone();
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": thread, "limit": 50})).await;
    let sent = entries["entries"].as_array().expect("entries").iter().find(|e| e["id"] == entry).expect("sent");
    assert_eq!(sent["data"]["level"], "ask", "{sent}");

    // A disconnected app takes its rows along, both ways.
    host.call("mcpClientRevoke", json!({"id": y.trim_start_matches("app:")})).await;
    let left = host.call("networkView", json!({})).await["accessRules"].to_string();
    assert!(!left.contains(&y), "{left}");
}
