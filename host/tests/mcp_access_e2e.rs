//! Outside apps driving threads over MCP (docs/features/mcp-access.md), against a real host and its local API
//! `agentCall` (what `codync-host mcp network --token` calls), with a scripted ACP agent: an app given every bot
//! starts a thread, waits on it, reads it, writes to it and stops another; a retry with the same request id starts
//! or sends nothing more; a narrowed call can't write; a revoked token stops at once.

use common::git::{git_repo, hold_git};
use common::host::Host;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a step of these flows may take at most.
const FLOW: Duration = Duration::from_secs(30);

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

/// `text` to `thread`, with `more` options.
fn to(thread: &Value, text: &str, more: Value) -> Value {
    let id = thread["taskId"].as_str().expect("a task id");
    with(&json!({"to": format!("thread:{id}"), "text": text}), more)
}

/// The reply to `request` in the inbox of the session `token`'s calls come from: `{bot, status, reply|detail}`.
async fn reply(host: &Host, token: &str, request: &Value) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let read = host.call("agentCall", call(token, "read_replies", json!({"requestId": request}))).await;
        let ended = |r: &&Value| r["requestId"] == *request && !matches!(r["status"].as_str(), Some("queued" | "sent"));
        if let Some(reply) = read["replies"].as_array().expect("replies is a list").iter().find(ended) {
            return reply.clone();
        }
        assert!(Instant::now() < deadline, "no reply to {request}: {read}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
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

    // New words for its work are the app's, framed as such for the agent, and the thread that ended works again; the same
    // request id gives nothing more (the launch's id is another tool's: it gives).
    let words = json!({"text": "and the docs", "clientRequestId": "r1"});
    let first = tool("thread_update", with(&thread, words)).await;
    assert_eq!(first["state"], "ended", "{first}");
    // The retry comes from a session that still has the tool list from before the rename.
    let second = tool("thread_send", with(&thread, json!({"message": "and the docs", "clientRequestId": "r1"}))).await;
    assert!(first["replayed"] == false && first["entryId"].is_string(), "{first}");
    assert_eq!((&second["replayed"], &second["entryId"]), (&json!(true), &first["entryId"]), "{second}");
    let again =
        task(&host, &bot, &id, |t| t["status"] == "done" && t["result"].as_str().unwrap().contains("the docs")).await;
    let result = again["result"].as_str().unwrap();
    assert!(result.contains("A message from Editor, an outside app"), "{result}");
    // What the thread came to is its answer, as a bot's reply is.
    let answer = reply(&host, &token, &first["requestId"]).await;
    assert_eq!((&answer["status"], &answer["bot"]), (&json!("completed"), &json!(format!("thread:{id}"))), "{answer}");
    assert!(answer["reply"].as_str().is_some_and(|b| b.contains("and the docs")), "{answer}");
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
    tool("thread_update", with(&thread, json!({"text": "Left", "clientRequestId": "not-an-answer"}))).await;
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

/// An app writes into its own Bypass thread and holds that one message to Ask: the message says its turn was lowered, as
/// the clients show it, and the next one, not held, doesn't.
#[tokio::test]
async fn a_message_an_app_holds_lower_in_its_own_thread_says_its_turn_was_lowered() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    let (token, _) = app(&host, "AppX", "allow").await;
    let tool = async |name: &str, arguments: Value| host.call("agentCall", call(&token, name, arguments)).await;
    let launch = json!({"message": "Fix", "botId": bot, "mode": "bypassPermissions", "approval": "allow"});
    let thread = tool("thread_launch", launch).await["thread"].clone();
    let id = thread["taskId"].as_str().expect("a task id").to_owned();
    for (words, more) in [("one", json!({"accessLimit": "ask"})), ("two", json!({}))] {
        task(&host, &bot, &id, |t| t["status"] == "done").await;
        tool("thread_update", with(&thread, with(&json!({"text": words}), more))).await;
    }
    let done = |t: &Value| t["status"] == "done" && t["result"].as_str().is_some_and(|r| r.contains("two"));
    let ended = task(&host, &bot, &id, done).await;
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": ended["thread"], "limit": 50})).await;
    let entries = entries["entries"].as_array().expect("entries");
    let held = |words: &str| {
        entries.iter().find(|e| e["data"]["text"] == words).expect("the app's message")["data"]["held"].clone()
    };
    assert_eq!((held("one"), held("two")), (json!("ask"), Value::Null));
    let one = entries.iter().find(|e| e["data"]["text"] == "one").expect("the app's message");
    assert_eq!(one["data"]["readByAgent"], true, "a session that starts anew may be told it: {one}");

    // The capsule names the app once, and in their conversation what the thread came to is the thread's.
    let link = entries.iter().find(|e| e["data"]["conversation"].is_object()).expect("a capsule");
    let link = &link["data"]["conversation"];
    assert_eq!((&link["name"], &link["app"]), (&json!("AppX"), &Value::Null), "{link}");
    let talk = host.call("history", json!({"botId": link["id"]})).await;
    let reports = talk["entries"].as_array().expect("entries").iter().filter(|e| e["data"]["exchange"] == "report");
    let from: Vec<_> =
        reports.map(|e| (&e["data"]["fromThread"]["taskId"], &e["data"]["fromThread"]["botId"])).collect();
    assert_eq!(from, vec![(&json!(id), &json!(bot)); 3], "{talk}");
}

/// Gives an app access with `allThreads` so it can see and message other threads on the bot.
async fn app_all_threads(host: &Host, label: &str, access: &str) -> (String, Value) {
    let body = json!({"label": label, "access": access, "scopes": ["threads", "allThreads"]});
    let made = host.call("mcpClientCreate", body).await;
    let token = made["token"].as_str().expect("token is a string").to_owned();
    (token, made["client"].clone())
}

/// An app at Ask writes to the user's thread on a Bypass bot: its side session answers, held to Ask, while the thread's
/// own turn goes on free; the app can't change its work.
#[tokio::test]
async fn the_side_session_of_a_thread_an_app_didnt_start_answers_it() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token, client) = app_all_threads(&host, "AppX", "ask").await;
    let (reader, _) = app_all_threads(&host, "Reader", "read").await;
    let (narrow, _) = app(&host, "Own threads only", "allow").await;
    let started = host.call("startThread", json!({"botId": bot, "text": "Local HOLD:local"})).await;
    let id = started["taskId"].as_str().expect("a task id").to_owned();
    let thread = json!({"botId": bot, "taskId": id});
    task(&host, &bot, &id, |t| t["status"] == "working").await;
    let refused = async |token: &str, args: Value| host.refused("agentCall", call(token, "send_message", args)).await;

    assert!(refused(&reader, to(&thread, "hi", json!({}))).await.contains("capability_denied"));
    assert!(refused(&narrow, to(&thread, "hi", json!({}))).await.contains("not_found"), "it doesn't see it");
    let update = with(&thread, json!({"text": "hi"}));
    let why = host.refused("agentCall", call(&token, "thread_update", update)).await;
    assert!(why.contains("only change the work of a thread you started"), "{why}");
    let sent = host
        .call(
            "agentCall",
            call(&token, "send_message", to(&thread, "what will you change?", json!({"clientRequestId": "q"}))),
        )
        .await;
    assert_eq!((&sent["status"], &sent["entryId"]), (&json!("queued"), &Value::Null), "{sent}");
    let again = host
        .call(
            "agentCall",
            call(&token, "send_message", to(&thread, "what will you change?", json!({"clientRequestId": "q"}))),
        )
        .await;
    assert_eq!((&again["requestId"], &again["replayed"]), (&sent["requestId"], &json!(true)));
    let answer = reply(&host, &token, &sent["requestId"]).await;
    assert_eq!(answer["status"], "completed", "{answer}");
    assert!(answer["reply"].as_str().is_some_and(|b| b.contains("what will you change?")), "{answer}");
    let side = session_modes(&host, &bot, "<outside_app");
    assert_eq!(side.last().map(String::as_str), Some("default"), "its side session was held to Ask: {side:?}");
    // The name this tool had asks a thread another app started too: only its own takes words for its work.
    let (other, _) = app_all_threads(&host, "AppY", "allow").await;
    let launch = json!({"botId": bot, "message": "Theirs"});
    let theirs = host.call("agentCall", call(&other, "thread_launch", launch)).await["thread"].clone();
    task(&host, &bot, theirs["taskId"].as_str().expect("a task id"), |t| t["status"] == "done").await;
    let old = call(&token, "thread_send", with(&theirs, json!({"message": "which branch?"})));
    assert!(
        host.refused("agentCall", old).await.contains("has ended"),
        "it is asked, as any thread that isn't its own"
    );
    let working = task(&host, &bot, &id, |t| t["status"] == "working").await;

    // The thread shows a capsule that leads to their conversation, and none of its words as a message of its own.
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": working["thread"], "limit": 50})).await;
    let entries = entries["entries"].as_array().expect("entries");
    let capsule = entries.iter().find(|e| e["data"]["conversation"]["name"] == "AppX").expect("a capsule");
    assert_eq!(capsule["data"]["conversation"]["state"], "answered", "{capsule}");
    assert!(!entries.iter().any(|e| e["kind"] == "user" && e["data"]["mcp"]["client"] == client["id"]));

    // Once it ended it answers no more, and its own turn ran free to the end.
    std::fs::write(host.workspace(&bot).join("release-local"), "").expect("released");
    task(&host, &bot, &id, |t| t["status"] == "done").await;
    let own = session_modes(&host, &bot, "Local HOLD:local");
    assert_eq!(own.last().map(String::as_str), Some("bypassPermissions"), "{own:?}");
    assert!(refused(&token, to(&thread, "and now?", json!({}))).await.contains("has ended"));
    let old = host.refused("agentCall", call(&token, "thread_send", with(&thread, json!({"message": "again"})))).await;
    assert!(old.contains("has ended"), "nor under the old name: {old}");
}

/// Starts a thread as `args` say for the app with `token`: how its tools name it, and its task's id.
async fn launched(host: &Host, token: &str, args: Value) -> (Value, String) {
    let thread = host.call("agentCall", call(token, "thread_launch", args)).await["thread"].clone();
    let id = thread["taskId"].as_str().expect("a task id").to_owned();
    (thread, id)
}

/// `text` asked of `thread` by the app with `token`: the request, once it was taken.
async fn asked(host: &Host, token: &str, thread: &Value, text: &str) -> Value {
    host.call("agentCall", call(token, "send_message", to(thread, text, json!({})))).await["requestId"].clone()
}

/// The app with `token` asks `thread` `question`, and its side session answers.
async fn answered(host: &Host, token: &str, thread: &Value, question: &str) {
    let request = asked(host, token, thread, question).await;
    let answer = reply(host, token, &request).await;
    assert_eq!(answer["status"], "completed", "{answer}");
    assert!(answer["reply"].as_str().is_some_and(|b| b.contains(question)), "{answer}");
}

/// Waits until a session of `bot`'s agent heard `words`: which one.
async fn heard(host: &Host, bot: &str, words: &str) -> Value {
    let mut session = Value::Null;
    common::eventually(words, FLOW, async || {
        let prompts = host.log(bot, "prompts.jsonl");
        let with_words = prompts.iter().find(|p| p["text"].as_str().is_some_and(|t| t.contains(words)));
        session = with_words.map(|p| p["session"].clone()).unwrap_or_default();
        !session.is_null()
    })
    .await;
    session
}

/// An app asks the thread it started after that one ended: a side session answers, held to the app, and the work stays as
/// it ended, where the user stopped it too. Nobody else is answered.
#[tokio::test]
async fn an_apps_own_thread_answers_it_after_it_ended_and_its_work_stays_as_it_was() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token, _) = app(&host, "AppX", "ask").await;
    let (other, _) = app_all_threads(&host, "AppY", "allow").await;
    let (narrow, _) = app(&host, "Own threads only", "allow").await;
    for (work, status, question) in
        [("Look", "done", "what did you find?"), ("Dig HOLD:never", "stopped", "how far were you?")]
    {
        let (thread, id) = launched(&host, &token, json!({"message": work, "botId": bot})).await;
        let own = heard(&host, &bot, work).await;
        if status == "stopped" {
            host.call("stopWork", json!({"botId": bot, "taskId": id})).await;
        }
        let ended = task(&host, &bot, &id, |t| t["status"] == status).await;
        for (who, why) in [(&other, "nothing was sent"), (&narrow, "not_found")] {
            let send = call(who, "send_message", to(&thread, question, json!({})));
            let refused = host.refused("agentCall", send).await;
            assert!(refused.contains(why), "{refused}");
        }
        // Asked again once it answered: what its side session handed on is read when it works again, never sooner.
        for question in [question, "anything else?"] {
            answered(&host, &token, &thread, question).await;
        }
        let side = session_modes(&host, &bot, question);
        assert_eq!(side.last().map(String::as_str), Some("default"), "{work}: held to the app's Ask: {side:?}");
        let now = task(&host, &bot, &id, |_| true).await;
        for field in ["status", "result", "startedAt", "endedAt", "stoppedBy"] {
            assert_eq!(now[field], ended[field], "{work}: {field}");
        }
        let turns = host.log(&bot, "prompts.jsonl").iter().filter(|p| p["session"] == own).count();
        assert_eq!(turns, 1, "{work}: its own session heard its work alone");
    }
}

/// A thread's work ends while its side sessions answer: the app that started it still gets its answer, and what another
/// app asked goes unanswered.
#[tokio::test]
async fn the_end_of_a_threads_work_leaves_what_the_app_that_started_it_asked() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let (token, _) = app(&host, "AppX", "allow").await;
    let (other, _) = app_all_threads(&host, "AppY", "allow").await;
    let work = json!({"message": "Look HOLD:look", "botId": bot, "approval": "allow"});
    let (thread, id) = launched(&host, &token, work).await;
    task(&host, &bot, &id, |t| t["status"] == "working").await;
    let own = asked(&host, &token, &thread, "PAUSE:own").await;
    heard(&host, &bot, "PAUSE:own").await;
    let others = asked(&host, &other, &thread, "PAUSE:others").await;
    heard(&host, &bot, "PAUSE:others").await;
    let release = |name: &str| std::fs::write(host.workspace(&bot).join(name), "").expect("released");
    release("release-look");
    task(&host, &bot, &id, |t| t["status"] == "done").await;
    let unanswered = reply(&host, &other, &others).await;
    assert_ne!(unanswered["status"], "completed", "{unanswered}");
    release("release-own");
    let answer = reply(&host, &token, &own).await;
    assert_eq!((&answer["status"], &answer["reply"]), (&json!("completed"), &json!("reply: PAUSE:own")), "{answer}");
}

/// A thread an app started that works in a worktree of its own.
struct InWorktree {
    host: Host,
    bot: String,
    token: String,
    project: PathBuf,
    worktree: PathBuf,
    thread: Value,
    id: String,
}

impl InWorktree {
    /// One at work on `work`. None where git isn't installed.
    async fn start(work: &str) -> Option<Self> {
        let host = Host::start().await;
        // Outside the host's own folder, which is never an app's to work in.
        let project = std::env::temp_dir().join(format!("codync-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&project).expect("create the test folder");
        if !git_repo(&project) {
            return None;
        }
        let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
        host.call("updateBot", json!({"id": bot, "projects": [project]})).await;
        let (token, _) = app(&host, "AppX", "allow").await;
        let args = json!({"message": work, "botId": bot, "approval": "allow", "folder": project, "place": "worktree"});
        let (thread, id) = launched(&host, &token, args).await;
        let working = task(&host, &bot, &id, |t| t["worktree"].is_object()).await;
        let worktree = PathBuf::from(working["worktree"]["path"].as_str().expect("a path"));
        common::eventually("its agent works", FLOW, async || worktree.join("prompts.jsonl").exists()).await;
        Some(Self { host, bot, token, project, worktree, thread, id })
    }

    fn release(&self, name: &str) {
        std::fs::write(self.worktree.join(name), "").expect("released");
    }

    async fn ended(&self, status: &str) {
        task(&self.host, &self.bot, &self.id, |t| t["status"] == status).await;
    }

    /// The app asks it something that its side session answers once `release-own` is there: the request, once that is at
    /// it in the worktree.
    async fn asked_there(&self) -> Value {
        let request = asked(&self.host, &self.token, &self.thread, "PAUSE:own").await;
        let there = async || last_heard(&self.worktree, "PAUSE:own");
        common::eventually("its side session answers in its worktree", FLOW, there).await;
        request
    }

    /// Its work is over and changed nothing in its worktree, which stays until its side session answered `request` there,
    /// whatever another thread does meanwhile. What the app asks next is answered from the project's folder.
    async fn answers_before_its_worktree_goes(self, request: Value) {
        let elsewhere = json!({"message": "Elsewhere", "botId": self.bot, "approval": "allow", "place": "here"});
        let (_, other) = launched(&self.host, &self.token, elsewhere).await;
        task(&self.host, &self.bot, &other, |t| t["status"] == "done").await;
        assert!(self.worktree.exists(), "its side session still answers there");
        self.release("release-own");
        let answer = reply(&self.host, &self.token, &request).await;
        assert_eq!(
            (&answer["status"], &answer["reply"]),
            (&json!("completed"), &json!("reply: PAUSE:own")),
            "{answer}"
        );

        // Windows can't remove a folder a process is still in: there it may stay, and the next answer come from it.
        if !cfg!(windows) {
            common::eventually("its worktree is removed", FLOW, async || !self.worktree.exists()).await;
        }
        answered(&self.host, &self.token, &self.thread, "and now?").await;
        assert!(last_heard(&self.project, "and now?") || cfg!(windows), "it works in the project's folder");
        let _ = std::fs::remove_dir_all(self.project);
    }
}

/// Whether what an agent that works in `folder` heard last holds `question`.
fn last_heard(folder: &Path, question: &str) -> bool {
    let last = common::json_lines(&folder.join("prompts.jsonl")).pop();
    last.is_some_and(|prompt| prompt["text"].as_str().is_some_and(|text| text.contains(question)))
}

/// The worktree a thread worked in goes with its end when nothing was done there, but not while its side session still
/// answers there what the app that started it asked before that end.
#[tokio::test]
async fn an_answer_under_way_as_an_apps_thread_ends_keeps_its_worktree() {
    let Some(on) = InWorktree::start("Look HOLD:look").await else { return };
    let request = on.asked_there().await;
    on.release("release-look");
    on.ended("done").await;
    on.answers_before_its_worktree_goes(request).await;
}

/// The same for what the app asks while that worktree is being looked over.
#[tokio::test]
async fn an_app_asks_its_own_thread_while_its_worktree_is_looked_over() {
    let Some(on) = InWorktree::start("Look HOLD:look").await else { return };
    hold_git(&on.project, &on.worktree);
    on.release("release-look");
    on.ended("done").await;
    let request = on.asked_there().await;
    on.release("release-git");
    on.answers_before_its_worktree_goes(request).await;
}

/// The same for a thread the user stopped, asked before its agent has ended its turn.
#[tokio::test]
async fn an_app_asks_its_own_thread_while_its_agent_still_stops_in_its_worktree() {
    let Some(on) = InWorktree::start("Dig HOLD:never FINISH:step").await else { return };
    on.host.call("stopWork", json!({"botId": on.bot, "taskId": on.id})).await;
    on.ended("stopped").await;
    let request = on.asked_there().await;
    on.release("release-step");
    on.answers_before_its_worktree_goes(request).await;
}

#[tokio::test]
async fn a_stricter_steer_waits_for_its_own_held_turn_whose_card_offers_no_always_allow() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes steer").await;
    host.call("updateBot", json!({"id": bot, "mode": "bypassPermissions"})).await;
    let (token_x, _) = app_all_threads(&host, "AppX", "allow").await;

    // App X opens a thread in Bypass that holds mid-turn.
    let launch = json!({"botId": bot, "message": "HOLD:free", "approval": "allow", "mode": "bypassPermissions"});
    let started = host.call("agentCall", call(&token_x, "thread_launch", launch)).await["thread"].clone();
    let id = started["taskId"].as_str().unwrap().to_owned();
    let working = task(&host, &bot, &id, |t| t["status"] == "working").await;
    let thread_id = working["thread"].as_str().unwrap().to_owned();

    // Wait until the agent has actually received the first prompt before steering.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !host.workspace(&bot).join("prompts.jsonl").exists() {
        assert!(Instant::now() < deadline, "timed out waiting for prompt");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // A call X itself holds to Ask, for the running Bypass turn: must wait, neither joining nor interrupting.
    let args = with(&started, json!({"text": "PERMISSION PERM_ALWAYS", "accessLimit": "ask"}));
    host.call("agentCall", call(&token_x, "thread_update", args)).await;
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

/// What the user took back of an app's words stays gone when the work is stopped and tried again in a new thread.
#[tokio::test]
async fn an_apps_message_the_user_removed_never_comes_back_with_the_work() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "modes").await;
    let (token, _) = app(&host, "AppX", "allow").await;
    let tool = async |name: &str, arguments: Value| host.call("agentCall", call(&token, name, arguments)).await;
    let launch = json!({"botId": bot, "message": "HOLD:first", "approval": "allow", "mode": "bypassPermissions"});
    let thread = tool("thread_launch", launch).await["thread"].clone();
    let id = thread["taskId"].as_str().expect("a task id").to_owned();
    let of_task = json!({"botId": bot, "taskId": id});
    let old = task(&host, &bot, &id, |t| t["status"] == "working").await["thread"].clone();
    let mut sent = Vec::new();
    for words in ["wrong words", "right words"] {
        let update = tool("thread_update", with(&thread, json!({"text": words, "accessLimit": "ask"}))).await;
        sent.push(update["entryId"].clone());
    }
    let back = host.call("recallQueued", with(&of_task, json!({"entryId": sent[0]}))).await;
    assert_eq!(back["text"], "wrong words", "{back}");
    host.call("stopWork", of_task.clone()).await;
    task(&host, &bot, &id, |t| t["status"] == "stopped").await;
    std::fs::write(host.workspace(&bot).join("release-first"), "").expect("release");

    host.call("retryWork", of_task).await;
    let done = task(&host, &bot, &id, |t| {
        t["status"] == "done" && t["result"].as_str().is_some_and(|result| result.contains("right words"))
    })
    .await;
    assert_ne!(done["thread"], old, "it started over");
    let entries = host.call("threadEntries", json!({"botId": bot, "threadId": done["thread"], "limit": 50})).await;
    assert!(!entries.to_string().contains("wrong words"), "{entries}");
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
    let args = to(&started, "cannot hold", json!({}));
    let refused = host.refused("agentCall", call(&token_x, "send_message", args)).await;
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
    let (token_x, _) = app_all_threads(&host, "AppX", "allow").await;

    // App X opens a thread in Bypass and lets its first turn finish.
    let launch = json!({"botId": bot, "message": "initial", "approval": "allow", "mode": "bypassPermissions"});
    let started = host.call("agentCall", call(&token_x, "thread_launch", launch)).await["thread"].clone();
    let id = started["taskId"].as_str().unwrap().to_owned();
    task(&host, &bot, &id, |t| t["status"] == "done").await;

    // A message X itself holds to Ask, which holds mid-turn.
    let args = with(&started, json!({"text": "HOLD:cut", "accessLimit": "ask"}));
    let sent = host.call("agentCall", call(&token_x, "thread_update", args)).await;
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
    // The answer outlives the restart: the thread kept whom to answer.
    assert_eq!(reply(&host, &token_x, &sent["requestId"]).await["status"], "completed");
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
    entries.map(|e| e["data"]["conversation"].clone()).filter(|c| c["app"].is_object()).collect()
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
    assert_eq!(rows[0]["state"], "answered", "{rows:?}");
    // The answer in the thread leads to the same conversation.
    let answer = told(&host, &bot, &done, "Chat: which database?").await;
    assert_eq!((&answer["conversation"]["id"], &answer["conversation"]["name"]), (&rows[0]["id"], &json!("Mika")));
    let snapshot = host.snapshot().await;
    let talk = snapshot["bots"].as_array().expect("a list").iter().find(|b| b["id"] == rows[0]["id"]);
    assert_eq!(talk.expect("their conversation")["conversation"]["level"], "ask", "what its capsule draws");

    // The bot's own chat was never held: the user's message there runs in the bot's own mode.
    // A late task report can supply the next final message before the chat gets "hello".
    host.call("send", json!({"botId": bot, "text": "hello"})).await;
    common::eventually("the user's chat prompt", Duration::from_secs(30), async || {
        read("prompts.jsonl").contains("hello")
    })
    .await;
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
    let between = snapshot["bots"].as_array().expect("a list").iter();
    let between = between.filter(|b| b["conversation"].is_object() && b["conversation"]["peer"].is_null()).count();
    assert_eq!(between, 0, "nothing in a conversation of the two bots");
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
            .filter(|p| p["text"].as_str().is_some_and(|t| !t.contains("<record with=")))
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
    // The app's own limit goes with its words, in the one conversation it has with Bo.
    let said = host.call("history", json!({"botId": conversation["id"]})).await;
    let asked = |words: &str| {
        let entries = said["entries"].as_array().expect("a list").iter();
        let mut asked = entries.filter(|e| e["data"]["text"] == words);
        asked.next().unwrap_or_else(|| panic!("{words} isn't in it: {said}"))["data"]["level"].clone()
    };
    assert_eq!((asked("which cache?"), asked("which queue?")), (Value::Null, json!("auto")));
    let snapshot = host.snapshot().await;
    let talks = snapshot["bots"].as_array().expect("a list").iter();
    let talks = talks.filter(|b| b["conversation"]["peer"]["name"] == "AppX" && b["members"] == json!([bo]));
    assert_eq!(talks.count(), 1);

    // Closed to X, Bo hears nothing; the thread's own bot, open to X, is asked like any other.
    rule(&host, "read").await;
    // A word nothing else puts in Bo's prompts.
    let id = launch(&host, format!("BOTQ:{bo} quokka-417;")).await;
    let refused = result(&host, &id, "Refused:").await;
    assert!(refused.contains("access rules don't let this thread's app message Bo"), "{refused}");
    let id = launch(&host, format!("BOTQ:{mika} hello;")).await;
    let own = result(&host, &id, "Heard bot:").await;
    assert!(own.contains("Chat: hello"), "{own}");
    assert!(!std::fs::read_to_string(host.workspace(&bo).join("prompts.jsonl")).expect("read").contains("quokka-417"));

    // A host restart cuts Bo's work off: Bo goes on with it, told so, and the thread that waits for it has its answer.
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
    assert!(cut.contains("answered your message") && cut.contains("Codync restarted"), "{cut}");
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
    // The thread reads what its side handed it, and works on as free as before.
    let done = task(&host, &bot, &local, |t| t["status"] == "done").await;
    assert!(done["result"].as_str().unwrap_or_default().contains("Heard thread:"), "{done}");
    let side = session_modes(&host, &bot, "<thread_message");
    assert_eq!(side.last().map(String::as_str), Some("default"), "its side session held to the app's Ask: {side:?}");
    let own = session_modes(&host, &bot, "Local HOLD:local");
    assert!(!own.is_empty() && own.iter().all(|m| m == "bypassPermissions"), "the thread itself never held: {own:?}");
}

/// Two apps' threads on one bot, and the user's rows between them: none lets messages through at the stricter level;
/// one that is closed stops that direction, its answers and the app's own `send_message` too.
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

    // No row: X's thread tells Y's, whose side session answers it at Ask.
    let theirs = launch(&token_y, "HOLD:first").await;
    task(&host, &bot, &id(&theirs), |t| t["status"] == "working").await;
    let asks = launch(&token_x, "PEERQ:AppY;").await;
    result(&asks, "Heard thread: what will you change?").await;
    std::fs::write(host.workspace(&bot).join("release-first"), "").expect("released");
    task(&host, &bot, &id(&theirs), |t| t["status"] == "done").await;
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
    let open = host.call("agentCall", call(&token_x, "send_message", to(&theirs, "open this way", json!({})))).await;
    let answer = reply(&host, &token_x, &open["requestId"]).await;
    assert!(answer["reply"].as_str().is_some_and(|b| b.contains("open this way")), "{answer}");

    // X's way to Y is closed: neither its thread nor the app itself writes there, or stops it.
    rule(&x, &y, "read").await;
    let refused = result(&launch(&token_x, "PEERQ:AppY;").await, "Refused:").await;
    assert!(refused.contains("closed messages from your app"), "{refused}");
    let send = call(&token_x, "send_message", to(&theirs, "not this way", json!({})));
    let refused = host.refused("agentCall", send).await;
    assert!(refused.contains("capability_denied"), "{refused}");
    let stop = host.refused("agentCall", call(&token_x, "thread_interrupt", theirs.clone())).await;
    assert!(stop.contains("mode_escalation_denied"), "{stop}");
    std::fs::write(host.workspace(&bot).join("release-second"), "").expect("released");
    task(&host, &bot, &id(&theirs), |t| t["status"] == "done").await;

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

    // Y at Allow, held to Ask by its row with X: the side session of X's thread answers it at Ask.
    rule(&y, &x, "ask").await;
    let ours = launch(&token_x, "HOLD:third").await;
    task(&host, &bot, &id(&ours), |t| t["status"] == "working").await;
    let sent = host.call("agentCall", call(&token_y, "send_message", to(&ours, "under the row", json!({})))).await;
    reply(&host, &token_y, &sent["requestId"]).await;
    let side = session_modes(&host, &bot, "under the row");
    assert_eq!(side.last().map(String::as_str), Some("default"), "{side:?}");
    std::fs::write(host.workspace(&bot).join("release-third"), "").expect("released");

    // A disconnected app takes its rows along, both ways.
    host.call("mcpClientRevoke", json!({"id": y.trim_start_matches("app:")})).await;
    let left = host.call("networkView", json!({})).await["accessRules"].to_string();
    assert!(!left.contains(&y), "{left}");
}
