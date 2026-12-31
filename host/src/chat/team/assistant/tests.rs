use super::super::STOPPED;
use super::super::tests::Fixture;
use super::*;
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::chat::team::control::tasks::Shape;
use crate::chat::team::mailbox::NOT_THE_USERS;
use crate::remote::cloud::Owner;
use crate::store::now_ms;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc::UnboundedReceiver;

const GPT: &str = "https://chatgpt.com/c.json";

/// A call from ChatGPT, as the cloud forwards it.
async fn call(hub: &Arc<Hub>, user: &str, tool: &str, args: &Value) -> Value {
    let call = json!({"t": "assistant.call", "id": "c1", "user": user, "client": GPT, "address": "chatgpt",
        "label": "ChatGPT", "tool": tool, "args": args});
    answer(hub, &call).await
}

/// `bot`'s running turn sends `text` to `bot:<to>`.
async fn bot_sends(hub: &Arc<Hub>, bot: &str, to: &str, text: &str) -> Value {
    crate::chat::team::tests::send_one(hub, bot, bot, Message { to, text, reply_to: None }).await.unwrap()
}

/// The reply letter to `request` waiting in the mailbox at `key`, without reading it.
fn reply(hub: &Hub, key: &str, request: &str) -> Option<Mail> {
    hub.network.sessions.letters(&hub.store, key).into_iter().find(|m| m.reply_to.as_deref() == Some(request))
}

/// Where ChatGPT's letters wait here.
fn gpt_box() -> String {
    crate::network::sessions::cloud_key(GPT)
}

/// The user lets `from` (`cloud:*`, `session:*`) work with any bot as it is set: the fixture agent lists no modes, so
/// under a ceiling it wouldn't take the request (`modes::sync_mode_under`).
async fn allow(hub: &Hub, from: &str) {
    crate::access::api::set(hub, &json!([{"from": from, "to": "*", "access": "allow"}]), &Value::Null).await.unwrap();
}

fn refused(v: &Value, why: &str) {
    assert!(v["ok"] == false && v["error"].as_str().unwrap().contains(why), "{v}");
}

/// What a state pull that found this computer in `user_1`'s account leaves.
fn in_account(hub: &Hub) {
    cloud::update_status(hub, |s| s.owner = Some(Owner { user_id: "user_1".into(), email: None }));
}

#[tokio::test]
async fn the_cloud_assistant_needs_the_switch_and_the_account_and_reads_replies_later() {
    let f = Fixture::new();
    let hub = &f.hub;
    refused(&call(hub, "user_1", "list_bots", &json!({})).await, "Cloud assistants are off");
    // Only a computer in an account can turn it on; off always works.
    let turn_on = || set_enabled(hub, true).unwrap_err().to_string();
    assert!(turn_on().contains("isn't connected to the Codync cloud yet"), "no state pull yet: {}", turn_on());
    hub.cloud_synced.store(true, Ordering::Release);
    assert!(turn_on().contains("isn't in your Codync account"), "{}", turn_on());
    assert!(!hub.cloud.status().assistants);
    set_enabled(hub, false).unwrap();
    in_account(hub);
    set_enabled(hub, true).unwrap();
    assert!(hub.cloud.status().assistants);
    refused(&call(hub, "user_2", "list_bots", &json!({})).await, "isn't in your Codync account");
    allow(hub, "cloud:*").await;

    let listed = call(hub, "user_1", "list_bots", &json!({"query": "b"})).await;
    assert_eq!((&listed["id"], &listed["result"]["bots"][0]["id"]), (&json!("c1"), &json!("b")));
    let sent = call(hub, "user_1", "send_message", &json!({"to": "bot:b", "text": "review this"})).await;
    let request = sent["result"]["requestId"].as_str().unwrap().to_owned();
    assert!(sent["result"]["note"].as_str().unwrap().contains("check_inbox"), "{sent}");
    f.until(|| reply(hub, &gpt_box(), &request).is_some()).await;
    let letter = reply(hub, &gpt_box(), &request).unwrap();
    assert_eq!(
        (letter.from.as_str(), letter.body.as_str(), letter.status),
        ("b", "reply: review this", Some(RequestStatus::Completed))
    );
    // Every result says how many letters wait for it on this computer.
    let listed = call(hub, "user_1", "list_bots", &json!({})).await;
    assert_eq!(
        (&listed["result"]["you"], &listed["result"]["unread"]),
        (&json!("chatgpt@cloud"), &json!(1)),
        "{listed}"
    );
    // read_replies, deprecated, still finds it, until a later read acknowledges it.
    let replies = call(hub, "user_1", "read_replies", &json!({"requestId": request})).await;
    assert_eq!(replies["result"]["replies"][0]["reply"], "reply: review this", "{replies}");
    assert!(replies["result"]["note"].as_str().unwrap().contains(NOT_THE_USERS), "{replies}");
    assert_eq!(call(hub, "user_1", "read_replies", &json!({})).await["result"]["replies"], json!([]));
    assert!(reply(hub, &gpt_box(), &request).is_none(), "acknowledged by the next read");
    // The bot's conversation with it shows who asked.
    assert_eq!(f.asked(&request).1.as_deref(), Some("ChatGPT"));
    refused(
        &call(hub, "user_1", "send_message", &json!({"to": "bot:nobody", "text": "hi"})).await,
        "unknown or hidden bot",
    );
    // A computer that left the account answers no one, even with the switch still on.
    cloud::update_status(hub, |s| s.owner = None);
    refused(&call(hub, "user_1", "list_bots", &json!({})).await, "isn't in your Codync account");
    f.shutdown().await;
}

#[tokio::test]
async fn each_assistant_app_is_named_in_the_bot_s_chat_and_reads_only_its_own_replies() {
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    let ask = async |client: &str, label: &str| {
        let v = answer(
            hub,
            &json!({"t": "assistant.call", "id": "c", "user": "user_1", "client": client, "label": label,
            "address": label.to_lowercase(), "tool": "send_message", "args": {"to": "bot:b", "text": "review this"}}),
        )
        .await;
        v["result"]["requestId"].as_str().unwrap().to_owned()
    };
    let gpt = ask("https://chatgpt.com/c.json", "ChatGPT").await;
    let claude = ask("https://claude.ai/c.json", "Claude").await;
    let (gpt_id, claude_id) = (cloud_id("https://chatgpt.com/c.json"), cloud_id("https://claude.ai/c.json"));
    assert!(gpt_id.starts_with("cloud:") && gpt_id.len() == 22 && gpt_id != claude_id, "{gpt_id}");
    let claude_box = crate::network::sessions::cloud_key("https://claude.ai/c.json");
    f.until(|| reply(hub, &gpt_box(), &gpt).is_some() && reply(hub, &claude_box, &claude).is_some()).await;
    // Each app's replies wait in its own mailbox.
    assert!(reply(hub, &gpt_box(), &claude).is_none() && reply(hub, &claude_box, &gpt).is_none());
    let (message, peer) = f.asked(&gpt);
    assert_eq!(peer.as_deref(), Some("ChatGPT"));
    assert_eq!(message.data["author"], *gpt_id);
    f.shutdown().await;
}

#[tokio::test]
async fn off_works_on_a_private_relay_too() {
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    // Moved to a private relay, as the relay restart shows it: no account there.
    hub.store.kv_set("test_cloud_url", "http://127.0.0.1:9").unwrap();
    hub.store.kv_set("test_cloud_token", "s3cret-token-value").unwrap();
    cloud::update_status(hub, |s| cloud::show(s, cloud::current(&hub.store).as_ref()));
    assert!(set_enabled(hub, true).unwrap_err().to_string().contains("private relay"));
    set_enabled(hub, false).unwrap();
    assert!(!crate::access::assistants_on(&hub.store));
    f.shutdown().await;
}

#[tokio::test]
async fn read_replies_tells_a_failed_request_from_a_stopped_one() {
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    allow(hub, "cloud:*").await;
    let ask = async |message: &str| {
        let sent = call(hub, "user_1", "send_message", &json!({"to": "bot:b", "text": message})).await;
        sent["result"]["requestId"].as_str().unwrap().to_owned()
    };
    let status = |request: &str| reply(hub, &gpt_box(), request).and_then(|m| m.status);

    let failed = ask("FAIL agent error").await;
    f.until(|| status(&failed) == Some(RequestStatus::Failed)).await;
    assert_ne!(reply(hub, &gpt_box(), &failed).unwrap().body, "");
    let stopped = ask("BLOCK long work").await;
    let running = || hub.assistant.running_of(&cloud_id(GPT), Some(&stopped));
    f.until(|| running().first().is_some_and(|r| r["status"] == "sent")).await;
    for conversation in crate::chat::team::conversation::of(&hub.store, "b") {
        rounds::stop(hub, &conversation);
    }
    f.until(|| status(&stopped) == Some(RequestStatus::Cancelled)).await;
    assert_eq!(reply(hub, &gpt_box(), &stopped).unwrap().body, STOPPED);
    assert!(running().is_empty(), "only running requests are kept in memory");
    f.shutdown().await;
}

/// Starts `end` and holds the store, which it needs to leave the letter: what `asker` is shown of its requests right
/// before that, and the end itself, which goes on once this returns.
fn before_its_letter(
    hub: &Arc<Hub>,
    asker: &str,
    end: impl FnOnce(&Hub) + Send + 'static,
) -> (Vec<Value>, tokio::task::JoinHandle<()>) {
    let held = hub.store.memory_read(|_| {
        let ending = tokio::task::spawn_blocking({
            let hub = hub.clone();
            move || end(&hub)
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while hub.assistant.running(asker) > 0 {
            assert!(std::time::Instant::now() < deadline, "the request never ended");
            std::thread::yield_now();
        }
        Ok((hub.assistant.running_of(asker, None), ending))
    });
    held.unwrap()
}

/// Every way a request ends, whether its letter has a mailbox to go to or that went meanwhile.
#[tokio::test]
async fn a_request_never_reads_as_ended_before_its_answer_is_there() {
    type End = fn(&Hub, Asked);
    let f = Fixture::new();
    let hub = &f.hub;
    let me = cloud_id(GPT);
    let kept = crate::remote::assistants::mailbox(hub, GPT, "chatgpt", "ChatGPT").unwrap().key;
    let ends: [(RequestStatus, &str, End); 4] = [
        (RequestStatus::Completed, "all green", |hub, asked| answered(hub, &asked.request, Ok("all green".into()))),
        (RequestStatus::Failed, "tests fail", |hub, asked| answered(hub, &asked.request, Err("tests fail".into()))),
        (RequestStatus::Cancelled, STOPPED, |hub, asked| cancelled(hub, &asked.request)),
        (RequestStatus::Completed, "the thread's words", |hub, asked| {
            thread_answered(hub, &[asked], "mine", RequestStatus::Completed, "the thread's words");
        }),
    ];
    for (status, words, end) in ends {
        for mailbox in [kept.as_str(), "cloud:forgotten"] {
            let request = uuid::Uuid::new_v4().to_string();
            let _ = hub.assistant.add(Reply::queued(&me, mailbox, &request, "b", "b", "status?"));
            let asked = Asked { request: request.clone(), mailbox: mailbox.into(), entry: "e1".into() };
            let (shown, ending) = before_its_letter(hub, &me, move |hub| end(hub, asked));
            assert_eq!(shown.len(), 1, "neither lost nor listed twice: {shown:?}");
            assert_eq!((&shown[0]["requestId"], &shown[0]["status"]), (&json!(request), &json!("sent")), "{status:?}");
            // It ends once: another end that comes now brings nothing.
            cancelled(hub, &request);
            ending.await.unwrap();
            let letters = hub.network.sessions.letters(&hub.store, mailbox);
            let answers = letters.iter().filter(|m| m.reply_to.as_deref() == Some(request.as_str()));
            let answers: Vec<_> = answers.map(|m| (m.status, m.body.as_str())).collect();
            assert_eq!(answers, if mailbox == kept { vec![(Some(status), words)] } else { vec![] });
            assert!(hub.assistant.running_of(&me, None).is_empty(), "{status:?}");
        }
    }
    f.shutdown().await;
}

/// The letter is there and the request not forgotten yet, as in the moment between the two.
#[tokio::test]
async fn a_request_whose_answer_just_came_is_listed_once() {
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    let mailbox = crate::remote::assistants::mailbox(hub, GPT, "chatgpt", "ChatGPT").unwrap();
    for request in ["r1", "r2"] {
        let _ = hub.assistant.add(Reply::queued(&cloud_id(GPT), &mailbox.key, request, "b", "b", "status?"));
    }
    let answer = Mail { status: Some(RequestStatus::Completed), ..Mail::new(None, "b", "all green", Some("r1")) };
    crate::chat::team::mailbox::post(hub, &mailbox, answer).unwrap();
    let read = call(hub, "user_1", "read_replies", &json!({})).await["result"].clone();
    let listed: Vec<_> = read["replies"].as_array().unwrap().iter().map(|r| (&r["requestId"], &r["status"])).collect();
    assert_eq!(listed, [(&json!("r2"), &json!("queued")), (&json!("r1"), &json!("completed"))], "{read}");
    assert_eq!((&read["replies"][1]["reply"], &read["running"]), (&json!("all green"), &json!(1)), "{read}");
    f.shutdown().await;
}

#[tokio::test]
async fn phones_hear_the_switch_through_the_network_view() {
    let f = Fixture::new();
    let hub = &f.hub;
    let mut events = hub.events.subscribe();
    let switched = |events: &mut tokio::sync::broadcast::Receiver<Value>| {
        std::iter::from_fn(|| events.try_recv().ok()).find(|e| e["type"] == "network").expect("a network event")
    };
    set_enabled(hub, false).unwrap();
    let view = &switched(&mut events)["network"];
    assert_eq!(
        (&view["assistants"], &view["assistantsAvailable"]),
        (&json!(false), &json!(false)),
        "not in an account yet"
    );
    in_account(hub);
    set_enabled(hub, true).unwrap();
    let view = &switched(&mut events)["network"];
    assert_eq!((&view["assistants"], &view["assistantsAvailable"]), (&json!(true), &json!(true)));
    f.shutdown().await;
}

#[tokio::test]
async fn a_bot_closed_to_cloud_assistants_is_neither_listed_nor_reached() {
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    hub.update_bot(&json!({"id": "b", "reachableByAssistants": false})).unwrap();
    let listed = call(hub, "user_1", "list_bots", &json!({})).await;
    let ids: Vec<&Value> = listed["result"]["bots"].as_array().unwrap().iter().map(|b| &b["id"]).collect();
    assert!(!ids.contains(&&json!("b")), "{listed}");
    refused(&call(hub, "user_1", "send_message", &json!({"to": "bot:b", "text": "hi"})).await, "isn't open to you");
    // Nor through another of the user's computers: this computer's switches decide its letters too.
    let bot = |id: &str| hub.store.bot(id).unwrap().unwrap().config;
    let letter = |id: &str| letter_access(hub, Some(GPT), &[id], Some(&bot(id)));
    assert!(letter("b").unwrap_err().to_string().contains("isn't open to you"));
    assert_eq!(letter("c").unwrap(), Access::Auto, "turning them on lets them in at Auto");
    set_enabled(hub, false).unwrap();
    assert!(letter("c").unwrap_err().to_string().contains("Cloud assistants are off"));
    f.shutdown().await;
}

#[tokio::test]
async fn an_answer_from_another_computer_waits_in_the_replies() {
    let f = Fixture::new();
    let hub = &f.hub;
    crate::remote::assistants::mailbox(hub, GPT, "chatgpt", "ChatGPT").unwrap();
    let added = |request: &str| Reply {
        asker: cloud_id(GPT),
        mailbox: gpt_box(),
        request: request.into(),
        bot: "Coder on laptop".into(),
        from: "coder@laptop".into(),
        quote: "status?".into(),
        status: RequestStatus::Sent,
        at: now_ms(),
        limited: true,
    };
    for request in ["l1", "l2"] {
        let _ = hub.assistant.add(added(request));
        remote::awaits_in_replies(hub, request, i64::MAX);
    }
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(remote::listen(hub.clone(), "network".into(), vec![], rx));
    let answer = |request: &str, body: &str, status: &str| codync_network::Message {
        id: format!("re-{request}"),
        from: "coder@laptop".parse().unwrap(),
        to: HANDLE.into(),
        body: body.into(),
        wake: true,
        reply_to: Some(request.into()),
        hops: 1,
        meta: Some(json!({"codync": status})),
        access: Access::Allow,
        level: Access::Allow,
    };
    tx.send(answer("l1", "all green", "completed")).await.unwrap();
    tx.send(answer("l2", "Couldn't finish: tests fail", "failed")).await.unwrap();
    f.until(|| reply(hub, &gpt_box(), "l2").is_some()).await;
    let (l1, l2) = (reply(hub, &gpt_box(), "l1").unwrap(), reply(hub, &gpt_box(), "l2").unwrap());
    assert_eq!(
        (l1.status, l1.body.as_str(), l1.from.as_str()),
        (Some(RequestStatus::Completed), "all green", "coder@laptop")
    );
    assert_eq!((l2.status, l2.body.as_str()), (Some(RequestStatus::Failed), "Couldn't finish: tests fail"));
    f.shutdown().await;
}

fn session(kind: AgentKind, id: &str) -> Caller {
    Caller { kind, session: Some(id.into()), process: "1-test".into(), cwd: "/work/api".into(), named: None }
}

#[tokio::test]
async fn an_apps_token_holds_its_messages_to_the_apps_level_and_bots() {
    use super::super::control::clients;
    use codync_network::AgentKind::{ClaudeCode, Codex};
    let f = Fixture::new();
    let hub = &f.hub;
    // The session itself may do anything; the token's app may only read, on no bot of this computer.
    allow(hub, "session:*").await;
    let grant = |v: Value| serde_json::from_value(v).unwrap();
    let (read, token) = clients::create(hub, grant(json!({"label": "Reader", "access": "read"}))).unwrap();
    let claude = session(ClaudeCode, "s1");
    let hi = json!({"to": "bot:b", "text": "hi"});
    let sent =
        local_call(hub, &claude, Some(&token), "send_message", &hi, Shape::Result).await.unwrap_err().to_string();
    assert!(sent.contains("may only read"), "a Read app sends nothing, on any path: {sent}");
    local_call(hub, &claude, Some(&token), "list_bots", &json!({}), Shape::Result).await.unwrap();
    let (_, off) = clients::create(hub, grant(json!({"label": "Off", "access": "deny"}))).unwrap();
    let denied =
        local_call(hub, &claude, Some(&off), "check_inbox", &json!({}), Shape::Result).await.unwrap_err().to_string();
    assert!(denied.contains("may not use"), "{denied}");
    // An app given some bots sees and writes to nothing else: no bot, session or cloud assistant (nor other computers,
    // which need a network this fixture hasn't).
    in_account(hub);
    crate::remote::assistants::mailbox(hub, GPT, "chatgpt", "ChatGPT").unwrap();
    local_call(hub, &session(Codex, "t1"), None, "whoami", &json!({}), Shape::Result).await.unwrap();
    let (_, narrow) = clients::create(hub, grant(json!({"label": "Narrow", "bots": []}))).unwrap();
    let listed = local_call(hub, &claude, Some(&narrow), "list_bots", &json!({}), Shape::Result).await.unwrap();
    assert_eq!(listed["bots"], json!([]), "{listed}");
    for to in ["b", "api-codex", "chatgpt@cloud"] {
        let args = json!({"to": format!("bot:{to}"), "text": "hi"});
        let sent = local_call(hub, &claude, Some(&narrow), "send_message", &args, Shape::Result)
            .await
            .unwrap_err()
            .to_string();
        assert!(sent.contains("isn't open to you"), "{to}: {sent}");
    }
    // Its rows hold it too: an app that may only read but one bot writes to no cloud assistant.
    let (rowed, ask_one) = clients::create(hub, grant(json!({"label": "One bot"}))).unwrap();
    let app = format!("app:{}", rowed["id"].as_str().unwrap());
    let rows = json!([{"from": "session:*", "to": "*", "access": "allow"},
        {"from": app, "to": "*", "access": "read"}, {"from": app, "to": "b", "access": "ask"}]);
    crate::access::api::set(hub, &rows, &Value::Null).await.unwrap();
    let to_cloud = json!({"to": "bot:chatgpt@cloud", "text": "hi"});
    let sent = local_call(hub, &claude, Some(&ask_one), "send_message", &to_cloud, Shape::Result)
        .await
        .unwrap_err()
        .to_string();
    assert!(sent.contains("only to read"), "{sent}");
    clients::revoke(hub, read["id"].as_str().unwrap()).unwrap();
    let revoked =
        local_call(hub, &claude, Some(&token), "whoami", &json!({}), Shape::Result).await.unwrap_err().to_string();
    assert!(revoked.contains("revoked"), "{revoked}");
    assert!(local_call(hub, &claude, Some("cdy_mcp_nothing"), "list_bots", &json!({}), Shape::Result).await.is_err());
    // An empty token is none: the sessions' own rules still hold.
    let off = json!([{"from": "session:*", "to": "*", "access": "deny"}]);
    crate::access::api::set(hub, &off, &Value::Null).await.unwrap();
    let empty =
        local_call(hub, &claude, Some(""), "list_bots", &json!({}), Shape::Result).await.unwrap_err().to_string();
    assert!(empty.contains("don't let its sessions"), "{empty}");
    allow(hub, "session:*").await;
    // The session without one still reaches the bot.
    local_call(hub, &claude, None, "send_message", &hi, Shape::Result).await.unwrap();
    f.shutdown().await;
}

#[tokio::test]
async fn a_session_on_this_computer_asks_without_the_cloud_and_reads_only_its_own_replies() {
    use codync_network::AgentKind::{ClaudeCode, Codex};
    let f = Fixture::new();
    let hub = &f.hub;
    // No cloud switch or account: it's on the computer, and the cloud scope doesn't apply to it.
    hub.update_bot(&json!({"id": "b", "reachableByAssistants": false})).unwrap();
    allow(hub, "session:*").await;
    let claude = session(ClaudeCode, "s1");
    let listed = local_call(hub, &claude, None, "list_bots", &json!({}), Shape::Result).await.unwrap();
    assert!(listed["bots"].as_array().unwrap().iter().any(|b| b["id"] == "b"), "{listed}");
    assert_eq!(listed["you"], "api-claude", "every result names the caller's address");
    let sent =
        local_call(hub, &claude, None, "send_message", &json!({"to": "bot:b", "text": "review this"}), Shape::Result)
            .await
            .unwrap();
    let request = sent["requestId"].as_str().unwrap().to_owned();
    f.until(|| reply(hub, &claude.key(), &request).is_some()).await;
    assert_eq!(reply(hub, &claude.key(), &request).unwrap().body, "reply: review this");
    assert!(reply(hub, &session(Codex, "t1").key(), &request).is_none(), "another session doesn't get it");
    let inbox = local_call(hub, &claude, None, "check_inbox", &json!({}), Shape::Result).await.unwrap();
    let letters = inbox["letters"].as_str().unwrap();
    assert!(letters.contains("status=\"completed\"") && letters.contains(&format!("replyTo=\"{request}\"")), "{inbox}");
    assert_eq!(f.asked(&request).1.as_deref(), Some("api-claude"));
    f.shutdown().await;
}

#[tokio::test]
async fn a_session_sends_to_another_only_as_its_rows_for_that_address_say() {
    use codync_network::AgentKind::{ClaudeCode, Codex};
    let f = Fixture::new();
    let hub = &f.hub;
    let limit = crate::store::Limit { on: true, at: 12 };
    crate::network::sessions::set_wake_limit(&hub.store, limit).unwrap();
    let (claude, codex) = (session(ClaudeCode, "s1"), session(Codex, "t1"));
    local_call(hub, &codex, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    let hi = json!({"to": "bot:api-codex", "text": "hi"});
    let send = || local_call(hub, &claude, None, "send_message", &hi, Shape::Result);
    // A row naming the other session denies it, whatever the catch-all lets in.
    let deny = json!([{"from": "session:*", "to": "api-codex", "access": "deny"}]);
    crate::access::api::set(hub, &deny, &Value::Null).await.unwrap();
    assert!(send().await.unwrap_err().to_string().contains("isn't open to you"));
    // Read only lists and reads: it sends nothing, to a session either.
    let read = json!([{"from": "session:*", "to": "*", "access": "read"}]);
    crate::access::api::set(hub, &read, &Value::Null).await.unwrap();
    assert!(send().await.unwrap_err().to_string().contains("only to read"));
    crate::access::api::set(hub, &json!([]), &Value::Null).await.unwrap();
    assert_eq!(send().await.unwrap()["status"], "delivered");
    f.shutdown().await;
}

#[tokio::test]
async fn sessions_mail_each_other_and_read_it_once() {
    use codync_network::AgentKind::{ClaudeCode, Codex};
    let f = Fixture::new();
    let hub = &f.hub;
    let limit = crate::store::Limit { on: true, at: 12 };
    crate::network::sessions::set_wake_limit(&hub.store, limit).unwrap();
    let (claude, codex) = (session(ClaudeCode, "s1"), session(Codex, "t1"));
    let me = local_call(hub, &codex, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    assert_eq!((&me["address"], &me["kind"], &me["tier"]), (&json!("api-codex"), &json!("codex"), &json!("pull")));
    let listed = local_call(hub, &claude, None, "list_bots", &json!({"kind": "codex"}), Shape::Result).await.unwrap();
    assert_eq!(listed["bots"][0]["id"], "api-codex", "{listed}");
    let sent = local_call(
        hub,
        &claude,
        None,
        "send_message",
        &json!({"to": "bot:api-codex", "text": "did the API change?"}),
        Shape::Result,
    )
    .await
    .unwrap();
    assert_eq!((&sent["status"], &sent["tier"]), (&json!("delivered"), &json!("pull")));
    let notice = local_call(hub, &codex, None, "read_replies", &json!({}), Shape::Result).await.unwrap();
    assert_eq!(notice["unread"], 1, "a count, never the text: {notice}");
    assert!(!notice.to_string().contains("did the API"));
    let inbox = local_call(hub, &codex, None, "check_inbox", &json!({}), Shape::Result).await.unwrap();
    assert!(inbox["letters"].as_str().unwrap().contains("from=\"api-claude\""), "{inbox}");
    assert!(
        local_call(hub, &codex, None, "whoami", &json!({}), Shape::Result).await.unwrap().get("unread").is_none(),
        "returned, so no longer unread"
    );
    // Not acknowledged (its MCP server never wrote the result): it comes back once, marked.
    let again = local_call(hub, &codex, None, "check_inbox", &json!({}), Shape::Result).await.unwrap();
    assert!(again["letters"].as_str().unwrap().contains("again=\"true\""), "{again}");
    let ack = json!({"cursor": again["cursor"]});
    assert_eq!(
        local_call(hub, &codex, None, super::super::mailbox::ACK_TOOL, &ack, Shape::Result).await.unwrap()["acked"],
        1
    );
    // A wait ends when a letter comes.
    let wait = json!({"waitSecs": 20});
    let waiting = local_call(hub, &codex, None, "check_inbox", &wait, Shape::Result);
    let later = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        local_call(hub, &claude, None, "send_message", &json!({"to": "bot:api-codex", "text": "again"}), Shape::Result)
            .await
            .unwrap();
    };
    let (inbox, ()) = tokio::join!(waiting, later);
    assert_eq!(inbox.unwrap()["count"], 1);
    // An explicit rename; the old address is never handed out again.
    let renamed =
        local_call(hub, &codex, None, "set_name", &json!({"name": "API Reviewer"}), Shape::Result).await.unwrap();
    assert_eq!(renamed["address"], "api-reviewer");
    let again =
        local_call(hub, &codex, None, "set_name", &json!({"name": "api-reviewer"}), Shape::Result).await.unwrap();
    assert_eq!(again["address"], "api-reviewer", "asking again keeps it");
    let next = local_call(hub, &session(Codex, "t2"), None, "whoami", &json!({}), Shape::Result).await.unwrap();
    assert_eq!(next["address"], "api-codex-2");
    f.shutdown().await;
}

#[tokio::test]
async fn the_cloud_answers_who_it_is_and_an_older_cloud_is_refused() {
    let f = Fixture::new();
    let hub = &f.hub;
    crate::access::set_assistants(&hub.store, true).unwrap();
    in_account(hub);
    // The Worker answers these itself.
    for tool in ["whoami", "set_name"] {
        refused(&call(hub, "user_1", tool, &json!({"name": "x"})).await, "unknown tool");
    }
    assert_eq!(call(hub, "user_1", "check_inbox", &json!({})).await["result"]["count"], 0);
    let old = json!({"t": "assistant.call", "id": "c", "user": "user_1", "tool": "list_bots", "args": {}});
    refused(&answer(hub, &old).await, "older than this computer's Codync");
    // Counted apart from other failures, so a cloud deployed after its hosts shows in analytics (#741).
    let app = App { client: None, address: None, label: None };
    let done = cloud_call(hub, "user_1", &app, "list_bots", &json!({}), Shape::Result).await;
    assert!(matches!(cloud_outcome(&done), ToolOutcome::OldCloud));
    let other: Result<Value> = Err(anyhow::anyhow!(OFF));
    assert!(matches!(cloud_outcome(&other), ToolOutcome::Failed));
    f.shutdown().await;
}

#[tokio::test]
async fn a_cloud_letter_through_another_computer_is_held_to_this_computers_rows_for_its_app() {
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    crate::access::change(&hub.store, |rows| {
        rows.push(Row::new(format!("cloud:{GPT}"), "b", Level::Ask));
        Ok(())
    })
    .unwrap();
    let bot = hub.store.bot("b").unwrap().unwrap().config;
    let letter = |client: Option<&str>| letter_access(hub, client, &["b"], Some(&bot)).unwrap();
    assert_eq!(letter(Some(GPT)), Access::Ask, "its app's own row");
    assert_eq!(letter(Some("https://claude.ai/x")), Access::Auto, "another app: cloud:*");
    assert_eq!(letter(None), Access::Auto, "a letter from an older computer names no app: cloud:* only");
    // The sending computer's row for it counts too: the stricter wins.
    assert_eq!(crate::access::stricter(Access::Allow, letter(Some(GPT))), Access::Ask);
    cloud::update_status(hub, |s| s.owner = None);
    assert!(letter_access(hub, Some(GPT), &["b"], Some(&bot)).is_err(), "out of the account, no cloud row applies");
    f.shutdown().await;
}

#[tokio::test]
async fn letters_from_another_computer_wait_in_a_sessions_mailbox() {
    let f = Fixture::new();
    let hub = &f.hub;
    let codex = session(AgentKind::Codex, "t1");
    let me = local_call(hub, &codex, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    let address = me["address"].as_str().unwrap().to_owned();
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::spawn(remote::listen(hub.clone(), "network".into(), vec![], rx));
    let letter = |from: &str, body: &str| codync_network::Message {
        id: uuid::Uuid::new_v4().to_string(),
        from: from.parse().unwrap(),
        to: address.clone(),
        body: body.into(),
        wake: true,
        reply_to: None,
        hops: 1,
        meta: None,
        access: Access::Allow,
        level: Access::Allow,
    };
    // Cloud assistants are off here, so the cloud assistant's letter through another computer stays out.
    tx.send(letter(&format!("{HANDLE}@laptop"), "from the cloud")).await.unwrap();
    tx.send(letter("lead@laptop", "review the API")).await.unwrap();
    f.until(|| hub.network.sessions.unread(&hub.store, &codex.key()) == 1).await;
    let inbox = local_call(hub, &codex, None, "check_inbox", &json!({}), Shape::Result).await.unwrap();
    let letters = inbox["letters"].as_str().unwrap();
    assert!(letters.contains("from=\"lead@laptop\"") && letters.contains("review the API"), "{inbox}");
    assert!(!letters.contains("from the cloud"), "{inbox}");
    f.shutdown().await;
}

#[test]
fn a_reply_with_no_room_is_refused_not_kept_and_dropped() {
    let replies = Replies(Mutex::new(Vec::new()));
    for n in 0..replies::KEEP {
        assert!(replies.add(Reply::queued("bot", "", &n.to_string(), "Coder", "coder", "hi")).is_some());
    }
    assert!(
        replies.add(Reply::queued("bot", "", "late", "Coder", "coder", "hi").unlimited()).is_none(),
        "no room for it"
    );
    assert_eq!(replies.0.locked().len(), replies::KEEP, "nothing else went");
}

#[tokio::test]
async fn a_bot_messages_a_session_and_gets_its_answer() {
    use codync_network::AgentKind::Codex;
    let f = Fixture::new();
    let hub = &f.hub;
    let codex = session(Codex, "t1");
    let me = local_call(hub, &codex, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    assert!(me["address"].is_string(), "{me}");
    // A session can't take a bot's id as its address, so it can't catch the bot's messages.
    let renamed = local_call(hub, &codex, None, "set_name", &json!({"name": "b"}), Shape::Result).await.unwrap();
    let address = renamed["address"].as_str().unwrap().to_owned();
    assert_ne!(address, "b", "{renamed}");
    hub.team.start_turn("b", 0);
    let listed =
        crate::chat::team::list_bots(hub, "b", "b", &json!({"kind": "codex", "query": address})).await.unwrap();
    // As the desktop e2e asks: narrowed to its address, with the same shape.
    assert_eq!(listed["bots"][0]["id"], *address, "{listed}");
    let sent = bot_sends(hub, "b", &address, "is the API done?").await;
    let request = sent["requestId"].as_str().unwrap().to_owned();
    let inbox = local_call(hub, &codex, None, "check_inbox", &json!({}), Shape::Result).await.unwrap();
    assert!(inbox["letters"].as_str().unwrap().contains(&format!("id=\"{request}\"")), "{inbox}");
    // Another session can't end it; the one it went to can.
    let other = session(Codex, "t2");
    let wrong = local_call(
        hub,
        &other,
        None,
        "send_message",
        &json!({"to": "bot:b", "text": "x", "replyTo": request}),
        Shape::Result,
    )
    .await;
    let wrong = wrong.unwrap_err().to_string();
    assert!(wrong.contains("went to another session"), "no new work on the bot either: {wrong}");
    // Paired with another bot's id, the answer is refused, and the request still waits for it.
    let mixed = json!({"to": "bot:nobody", "text": "yes", "replyTo": request});
    let mixed = local_call(hub, &codex, None, "send_message", &mixed, Shape::Result).await.unwrap_err().to_string();
    assert!(mixed.contains("answer it with to"), "{mixed}");
    let answer = json!({"to": "bot:b", "text": "yes, merged", "replyTo": request});
    assert_eq!(
        local_call(hub, &codex, None, "send_message", &answer, Shape::Result).await.unwrap()["status"],
        "delivered"
    );
    // Sent again (a retry), it's delivered already: no new request to the bot.
    assert_eq!(
        local_call(hub, &codex, None, "send_message", &answer, Shape::Result).await.unwrap()["status"],
        "delivered"
    );
    f.until(|| f.asked(&request).0.data["request"]["state"] == "answered").await;
    let conversation = f.asked(&request).0.bot_id;
    let said = hub.store.history(&conversation, i64::MAX, 50).unwrap();
    assert!(said.iter().any(|e| e.data["text"] == "yes, merged"));

    // A request whose letter a full inbox drops unread ends, as failed.
    hub.team.start_turn("b", 0);
    let sent = bot_sends(hub, "b", &address, "still there?").await;
    let dropped = sent["requestId"].as_str().unwrap().to_owned();
    for n in 0..100 {
        local_call(
            hub,
            &other,
            None,
            "send_message",
            &json!({"to": format!("bot:{address}"), "text": format!("note {n}")}),
            Shape::Result,
        )
        .await
        .unwrap();
    }
    f.until(|| f.asked(&dropped).0.data["request"]["state"] == "failed").await;
    f.shutdown().await;
}

/// Bot `b` asks the session `codex`, which answers `text`: the request's id.
async fn session_answers(hub: &Arc<Hub>, codex: &Caller, text: &str) -> String {
    let me = local_call(hub, codex, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    hub.team.start_turn("b", 0);
    let sent = bot_sends(hub, "b", me["address"].as_str().unwrap(), "is the API done?").await;
    let request = sent["requestId"].as_str().unwrap().to_owned();
    let answer = json!({"to": "bot:b", "text": text, "replyTo": request});
    local_call(hub, codex, None, "send_message", &answer, Shape::Result).await.unwrap();
    request
}

/// The level bot `b` reads the answer to its request `request` at: `words`, which keep the turn that reads them going
/// (`HOLD_REPLY`). That is its side's in their conversation, never its own chat's.
async fn read_at(f: &Fixture, request: &str, words: &str) -> Access {
    let hub = &f.hub;
    let side = crate::chat::group::chats::id(&f.asked(request).0.bot_id, "b");
    f.until(|| f.prompts_of("b").iter().any(|prompt| prompt.contains(words))).await;
    let level = hub.ceilings.access(&side);
    assert!(!hub.ceilings.holds("b"), "its own chat is never held");
    assert!(!hub.runtime("b").turn_runs(), "nor reads it, at {level:?}");
    std::fs::write(f.dir.join("b").join("release"), "").unwrap();
    level
}

/// A session's answer is read at the level its row gives it on the bot, Auto until the user picks another.
#[tokio::test]
async fn a_sessions_answer_is_read_at_its_row() {
    for (row, level) in [(None, Access::Auto), (Some("ask"), Access::Ask), (Some("allow"), Access::Allow)] {
        let f = Fixture::new();
        f.careful("b");
        if let Some(access) = row {
            let rows = json!([{"from": "session:*", "to": "b", "access": access}]);
            crate::access::api::set(&f.hub, &rows, &Value::Null).await.unwrap();
        }
        let request = session_answers(&f.hub, &session(AgentKind::Codex, "t1"), "HOLD_REPLY yes, merged").await;
        assert_eq!(read_at(&f, &request, "yes, merged").await, level, "{row:?}");
        f.shutdown().await;
    }
}

/// A bot whose agent has no mode careful enough for that level still hears the answer: its own chat gets it framed as
/// the session's words.
#[tokio::test]
async fn a_sessions_answer_the_bots_agent_cant_be_held_to_comes_to_its_chat_framed() {
    let f = Fixture::new();
    session_answers(&f.hub, &session(AgentKind::Codex, "t1"), "yes, merged").await;
    f.until(|| !f.records_of("b").is_empty()).await;
    let heard = f.records_of("b");
    assert!(heard[0].contains("yes, merged") && heard[0].contains(r#"level="auto""#), "{heard:?}");
    assert_eq!(f.prompts_of("b"), Vec::<String>::new(), "in no turn of its own");
    f.shutdown().await;
}

/// A cloud assistant's answer is read at its own row, whatever the other assistants and the sessions here may do.
#[tokio::test]
async fn a_cloud_assistants_answer_is_read_at_its_own_row() {
    let f = Fixture::new();
    f.careful("b");
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    crate::remote::assistants::mailbox(hub, GPT, "chatgpt", "ChatGPT").unwrap();
    let rows = json!([
        {"from": Sender::Cloud(GPT.into()).word(), "to": "*", "access": "ask"},
        {"from": "cloud:*", "to": "*", "access": "allow"}, {"from": "session:*", "to": "*", "access": "allow"},
    ]);
    crate::access::api::set(hub, &rows, &Value::Null).await.unwrap();
    hub.team.start_turn("b", 0);
    let sent = bot_sends(hub, "b", "chatgpt@cloud", "is it out?").await;
    let request = sent["requestId"].as_str().unwrap();
    let answer = json!({"to": "bot:b", "text": "HOLD_REPLY it is out", "replyTo": request});
    assert_eq!(call(hub, "user_1", "send_message", &answer).await["result"]["status"], "delivered");
    assert_eq!(read_at(&f, request, "it is out").await, Access::Ask);
    f.shutdown().await;
}

#[tokio::test]
async fn a_hook_tells_its_session_of_new_mail_once() {
    use crate::chat::team::mailbox::{HookAsk, hook};
    use codync_network::AgentKind::{ClaudeCode, Codex};
    let f = Fixture::new();
    let hub = &f.hub;
    let limit = crate::store::Limit { on: true, at: 12 };
    crate::network::sessions::set_wake_limit(&hub.store, limit).unwrap();
    let (claude, codex) = (session(ClaudeCode, "s1"), session(Codex, "t1"));
    assert_eq!(
        hook(hub, Codex, "t1", HookAsk::default()).await.unwrap(),
        json!({}),
        "a session its MCP server never registered"
    );
    local_call(hub, &codex, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    assert_eq!(hook(hub, Codex, "t1", HookAsk::default()).await.unwrap(), json!({}), "no mail");
    assert_eq!(
        local_call(hub, &codex, None, "whoami", &json!({}), Shape::Result).await.unwrap()["tier"],
        "turn",
        "its hook runs"
    );
    let listed = local_call(hub, &claude, None, "list_bots", &json!({"kind": "codex"}), Shape::Result).await.unwrap();
    assert_eq!(listed["bots"][0]["tier"], "turn", "{listed}");
    let sent = local_call(
        hub,
        &claude,
        None,
        "send_message",
        &json!({"to": "bot:api-codex", "text": "did the API change?"}),
        Shape::Result,
    )
    .await
    .unwrap();
    assert_eq!(sent["tier"], "turn");
    let told = hook(hub, Codex, "t1", HookAsk::default()).await.unwrap();
    assert!(told["notice"].as_str().unwrap().contains("1 letter(s)"), "{told}");
    assert!(!told.to_string().contains("did the API"), "a count, never the text");
    assert_eq!(
        hook(hub, Codex, "t1", HookAsk::default()).await.unwrap(),
        told,
        "told again until its hook confirms it"
    );
    assert_eq!(
        hook(hub, Codex, "t1", HookAsk { told: told["letter"].as_str(), ..HookAsk::default() }).await.unwrap()["saved"],
        true
    );
    assert_eq!(
        hook(hub, Codex, "t1", HookAsk { told: told["letter"].as_str(), ..HookAsk::default() }).await.unwrap()["saved"],
        false,
        "nothing new"
    );
    assert_eq!(hook(hub, Codex, "t1", HookAsk::default()).await.unwrap(), json!({}), "told once");
    f.shutdown().await;
}

#[tokio::test]
async fn a_push_waits_for_a_letter_and_wakes_a_session_only_so_often() {
    use crate::chat::team::mailbox::{HookAsk, hook};
    use crate::network::sessions::Tier;
    const WAKES_PER_HOUR: usize = 12;
    use codync_network::AgentKind::{ClaudeCode, Codex};
    let f = Fixture::new();
    let hub = &f.hub;
    let limit = crate::store::Limit { on: true, at: 12 };
    crate::network::sessions::set_wake_limit(&hub.store, limit).unwrap();
    let (claude, codex) = (session(ClaudeCode, "s1"), session(Codex, "t1"));
    local_call(hub, &claude, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    let push = |told: Option<String>, secs: u64| async move {
        let ask = HookAsk {
            told: told.as_deref(),
            tier: Tier::Push,
            wait: std::time::Duration::from_secs(secs),
            ..HookAsk::default()
        };
        hook(hub, ClaudeCode, "s1", ask).await.unwrap()
    };
    let send = || async {
        local_call(hub, &codex, None, "send_message", &json!({"to": "bot:api-claude", "text": "hi"}), Shape::Result)
            .await
            .unwrap();
    };
    let waiting = push(None, 20);
    let later = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        send().await;
    };
    let (told, ()) = tokio::join!(waiting, later);
    assert!(told["notice"].as_str().unwrap().contains("1 letter(s)"), "a wait ends when a letter comes: {told}");
    assert_eq!(local_call(hub, &claude, None, "whoami", &json!({}), Shape::Result).await.unwrap()["tier"], "push");
    assert_eq!(push(told["letter"].as_str().map(str::to_owned), 0).await["saved"], true);
    for _ in 1..WAKES_PER_HOUR {
        send().await;
        let told = push(None, 0).await;
        push(told["letter"].as_str().map(str::to_owned), 0).await;
    }
    send().await;
    assert_eq!(push(None, 0).await, json!({}), "an hour's wakes are used up: it reads its mail itself");
    f.shutdown().await;
}

#[tokio::test]
async fn a_bot_and_a_session_write_to_a_cloud_assistant_and_get_its_answers() {
    use codync_network::AgentKind::Codex;
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    crate::remote::assistants::mailbox(hub, GPT, "chatgpt", "ChatGPT").unwrap();
    // Always open to this computer's bots, the Cloud assistants switch off or on.
    let listed = crate::chat::team::list_bots(hub, "b", "b", &json!({"kind": "cloud"})).await.unwrap();
    assert_eq!(
        (&listed["bots"][0]["id"], &listed["bots"][0]["kind"]),
        (&json!("chatgpt@cloud"), &json!("cloud")),
        "{listed}"
    );
    hub.team.start_turn("b", 0);
    let sent = bot_sends(hub, "b", "chatgpt@cloud", "the build is green").await;
    assert!(sent["note"].as_str().unwrap().contains("through Codync's cloud to ChatGPT"), "{sent}");
    let letter = sent["requestId"].as_str().unwrap().to_owned();
    assert_eq!(f.hub.network.sessions.unread(&hub.store, &gpt_box()), 1);
    assert_eq!(crate::remote::assistants::view(hub), json!([]), "off the Codync cloud the card shows none");
    // It reads through the cloud, which needs the switch on.
    set_enabled(hub, true).unwrap();
    // Every read hands back a cursor (this one passes the one before).
    let inbox =
        call(hub, "user_1", "check_inbox", &json!({"waitSecs": 30, "cursor": "before"})).await["result"].clone();
    assert!(inbox["letters"].as_str().unwrap().contains(&format!("id=\"{letter}\"")), "{inbox}");
    let cursor = inbox["cursor"].as_str().unwrap().to_owned();
    // A read whose answer was lost: the next one names another cursor, and the letter comes back once.
    let again = call(hub, "user_1", "check_inbox", &json!({"cursor": "lost"})).await["result"].clone();
    assert!(again["letters"].as_str().unwrap().contains("again=\"true\""), "{again}");
    let acked = call(
        hub,
        "user_1",
        "check_inbox",
        &json!({"cursor": format!("{cursor},{}", again["cursor"].as_str().unwrap())}),
    )
    .await;
    assert_eq!(acked["result"]["count"], 0);
    assert!(hub.network.sessions.letters(&hub.store, &gpt_box()).is_empty(), "acknowledged, it goes");
    // Its answer comes back as the bot's reply turn.
    let answer = json!({"to": "bot:b", "text": "great, ship it", "replyTo": letter});
    assert_eq!(call(hub, "user_1", "send_message", &answer).await["result"]["status"], "delivered");
    f.until(|| f.asked(&letter).0.data["request"]["state"] == "answered").await;

    // A session writes too, by the bare name nothing else here has, and the answer comes to its inbox.
    let codex = session(Codex, "t1");
    let sent = local_call(
        hub,
        &codex,
        None,
        "send_message",
        &json!({"to": "bot:chatgpt", "text": "API ready?"}),
        Shape::Result,
    )
    .await
    .unwrap();
    assert_eq!(sent["to"], "chatgpt@cloud", "{sent}");
    let id = sent["letterId"].as_str().unwrap().to_owned();
    let inbox = call(hub, "user_1", "check_inbox", &json!({})).await["result"].clone();
    assert!(inbox["letters"].as_str().unwrap().contains("from=\"api-codex\""), "{inbox}");
    let answer = json!({"to": "bot:api-codex", "text": "yes", "replyTo": id});
    assert_eq!(call(hub, "user_1", "send_message", &answer).await["result"]["status"], "delivered");
    let letters = hub.network.sessions.letters(&hub.store, &codex.key());
    assert_eq!((letters[0].from.as_str(), letters[0].body.as_str()), ("chatgpt@cloud", "yes"));
    // It can't write to a session that never wrote to it.
    let stray = json!({"to": "bot:api-codex", "text": "hi", "replyTo": "made-up"});
    refused(&call(hub, "user_1", "send_message", &stray).await, "unknown or hidden bot");
    f.shutdown().await;
}

#[tokio::test]
async fn a_bot_keeps_its_name_and_x_at_cloud_still_names_the_assistant() {
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    // The bot "b" was there first: the assistant called b doesn't take the name from it.
    crate::remote::assistants::mailbox(hub, GPT, "b", "ChatGPT").unwrap();
    hub.team.start_turn("c", 0);
    let to_bot = bot_sends(hub, "c", "b", "hi").await;
    assert_eq!(to_bot["botId"], "b", "the bare name is the bot's: {to_bot}");
    hub.team.start_turn("c", 0);
    let to_cloud = bot_sends(hub, "c", "b@cloud", "hi").await;
    assert_eq!(to_cloud["botId"], "b@cloud", "{to_cloud}");
    // A computer called cloud is always named with its network.
    assert!(super::super::cloud_mail::mailbox_named(hub, "b@cloud.home").unwrap().is_none());
    assert!(super::super::cloud_mail::mailbox_named(hub, "nobody@cloud").is_err());
    f.shutdown().await;
}

#[tokio::test]
async fn a_change_of_account_drops_the_assistants_running_requests_and_mail() {
    let f = Fixture::new();
    let hub = &f.hub;
    let account = |id: &str| Owner { user_id: id.into(), email: None };
    crate::remote::owner::remember(hub, Some(&account("user_1"))).unwrap();
    in_account(hub);
    hub.cloud_synced.store(true, Ordering::Release);
    set_enabled(hub, true).unwrap();
    let sent = call(hub, "user_1", "send_message", &json!({"to": "bot:b", "text": "review this"})).await;
    let request = sent["result"]["requestId"].as_str().unwrap().to_owned();
    assert_eq!(hub.assistant.running_of(&cloud_id(GPT), None).len(), 1);
    // The computer moves to user_2's account: its same app must not get user_1's reply or mail.
    crate::remote::owner::remember(hub, Some(&account("user_2"))).unwrap();
    assert!(hub.assistant.running_of(&cloud_id(GPT), None).is_empty(), "the request is forgotten");
    assert!(hub.network.sessions.clouds(&hub.store).is_empty(), "with its mailbox");
    answered(hub, &request, Ok("done".into()));
    assert!(reply(hub, &gpt_box(), &request).is_none(), "its late reply lands nowhere");
}

/// An agent that isn't a Codync bot writes to the bots, sessions and assistants `list_bots` lists, and to no one else.
#[tokio::test]
async fn an_outside_agent_writes_only_to_what_it_can_list() {
    use codync_network::AgentKind::ClaudeCode;
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    let claude = session(ClaudeCode, "s1");
    for to in ["user", "coordinator", "thread:t1", "b", "bot:"] {
        let args = json!({"to": to, "text": "hi"});
        assert_eq!(call(hub, "user_1", SEND, &args).await["ok"], false, "{to}");
        assert!(local_call(hub, &claude, None, SEND, &args, Shape::Result).await.is_err(), "{to}");
    }
    refused(&call(hub, "user_1", SEND, &json!({"to": "user", "text": "hi"})).await, "takes to \"bot:<id>\"");
    // What only a thread takes is refused for a bot, never ignored.
    let only_thread = [("clientRequestId", json!("r1")), ("accessLimit", json!("ask"))];
    for (more, value) in only_thread {
        let mut args = json!({"to": "bot:b", "text": "hi"});
        args[more] = value;
        refused(&call(hub, "user_1", SEND, &args).await, "only for a thread");
    }
    assert_eq!(f.finals("b"), [""; 0]);
    f.shutdown().await;
}

/// A session open since before this host was updated, and an older cloud, still call the tool `message_bot`.
#[tokio::test]
async fn a_caller_from_before_the_rename_still_gets_its_message_through() {
    use codync_network::AgentKind::ClaudeCode;
    let f = Fixture::new();
    let hub = &f.hub;
    in_account(hub);
    set_enabled(hub, true).unwrap();
    allow(hub, "cloud:*").await;
    let old = json!({"botId": "b", "message": "review this"});
    let sent = call(hub, "user_1", "message_bot", &old).await;
    let request = sent["result"]["requestId"].as_str().unwrap().to_owned();
    f.until(|| reply(hub, &gpt_box(), &request).is_some()).await;
    assert_eq!(reply(hub, &gpt_box(), &request).unwrap().body, "reply: review this");
    let claude = session(ClaudeCode, "s1");
    allow(hub, "session:*").await;
    let sent = local_call(hub, &claude, None, "message_bot", &old, Shape::Task).await.unwrap();
    assert_eq!(sent["resultType"], "task", "a client that takes tasks still gets one: {sent}");
    // It is listed nowhere.
    let listed = tools().to_string();
    assert!(!listed.contains("message_bot") && !listed.contains("thread_send"));
    f.shutdown().await;
}

/// Claude Code's session `s1` here, with two threads of bot `a` that work while their stand-in actors are held: `mine`,
/// which it started, and `theirs`, which another session did.
async fn with_threads(hub: &Arc<Hub>) -> (Caller, [UnboundedReceiver<Cmd>; 2]) {
    allow(hub, "session:*").await;
    let claude = session(AgentKind::ClaudeCode, "s1");
    let me = local_call(hub, &claude, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    let mine = format!("session:{}", me["address"].as_str().unwrap());
    let bot = hub.store.bot("a").unwrap().unwrap().config;
    let task = |id: &str, from: &str| {
        let thread = BotConfig { id: format!("thread-{id}"), thread_of: Some("a".into()), ..bot.clone() };
        hub.store.save_bot(&thread).unwrap();
        json!({"id": id, "title": id, "brief": "x", "status": "working", "order": 1, "createdAt": 0, "startedAt": 1,
            "thread": thread.id, "source": {"kind": "user"},
            "startedBy": {"client": "local", "label": "Claude", "level": "allow", "from": from}})
    };
    let tasks = [task("mine", &mine), task("theirs", "session:other")];
    hub.store.kv_set("work.a", &json!(tasks).to_string()).unwrap();
    (claude, ["thread-mine", "thread-theirs"].map(|thread| hub.attach_bot_for_test(thread)))
}

/// `caller` writes `text` to the thread of `task`.
async fn to_thread(hub: &Arc<Hub>, caller: &Caller, task: &str, text: &str, shape: Shape) -> Value {
    local_call(hub, caller, None, SEND, &json!({"to": format!("thread:{task}"), "text": text}), shape).await.unwrap()
}

/// `caller` gives the work of `task`, a thread of bot `a` it started, the words `text`.
async fn to_work(hub: &Arc<Hub>, caller: &Caller, task: &str, text: &str, shape: Shape) -> Value {
    let words = json!({"botId": "a", "taskId": task, "text": text});
    local_call(hub, caller, None, "thread_update", &words, shape).await.unwrap()
}

/// A call kept as `thread_send` answers its retry under that name, though the name now stands for `thread_update`.
#[tokio::test]
async fn a_retry_under_the_old_name_is_the_call_kept_under_it() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, _busy) = with_threads(hub).await;
    let asks = json!({"to": "thread:mine", "text": "how far?", "clientRequestId": "r1"});
    let kept = local_call(hub, &claude, None, SEND, &asks, Shape::Result).await.unwrap();
    let old = |key: &str| json!({"botId": "a", "taskId": "mine", "message": "how far?", "clientRequestId": key});
    let again = local_call(hub, &claude, None, "thread_send", &old("r1"), Shape::Result).await.unwrap();
    assert_eq!((&again["replayed"], &again["requestId"]), (&json!(true), &kept["requestId"]), "{again}");
    let other = local_call(hub, &claude, None, "thread_send", &old("r2"), Shape::Result).await.unwrap();
    assert_eq!(other["replayed"], false, "{other}");
    f.shutdown().await;
}

/// A thread this session started answers each of its messages when it ends; one another session started answers from
/// its side session, as a task for a client that takes them.
#[tokio::test]
async fn a_threads_answers_come_back_as_a_bots_do() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, _busy) = with_threads(hub).await;

    let first = to_work(hub, &claude, "mine", "look", Shape::Result).await;
    let second = to_work(hub, &claude, "mine", "look", Shape::Result).await;
    assert!(first["entryId"].is_string() && first["requestId"] != second["requestId"], "{first} {second}");
    crate::chat::work::stop(hub, "a", Some("mine")).unwrap();
    let key = claude.key();
    let letter = |sent: &Value| reply(hub, &key, sent["requestId"].as_str().unwrap()).expect("a letter");
    assert_eq!(
        (letter(&second).status, letter(&second).from.as_str()),
        (Some(RequestStatus::Cancelled), "thread:mine")
    );
    assert!(letter(&second).body.contains("was stopped"));
    assert!(letter(&first).body.contains(second["requestId"].as_str().unwrap()), "it leads to the newest one's");
    assert_eq!(hub.assistant.running_of(&key, None).len(), 0);

    let task = to_thread(hub, &claude, "theirs", "look", Shape::Task).await;
    assert_eq!(task["resultType"], "task", "{task}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let done = loop {
        let args = json!({"taskId": task["taskId"]});
        let now = local_call(hub, &claude, None, "tasks_get", &args, Shape::Result).await.unwrap();
        if now["status"] == "completed" {
            break now;
        }
        assert!(std::time::Instant::now() < deadline, "{now}");
        // Seldom enough to stay under the calls a minute an outsider has.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    };
    let result = done["result"].to_string();
    assert!(result.contains("look") && result.contains(NOT_THE_USERS), "{done}");
    f.shutdown().await;
}

/// A full mailbox drops its oldest unread letter for the answer a thread's end leaves there. When that letter was the
/// request of another thread, which hears so under the box's lock, the box is still free afterwards.
#[tokio::test]
async fn a_threads_end_answers_into_a_full_mailbox_and_leaves_the_box_free() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, _busy) = with_threads(hub).await;
    let me = local_call(hub, &claude, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    let bot = hub.store.bot("a").unwrap().unwrap().config;
    let asks = BotConfig { id: "thread-asks".into(), thread_of: Some("a".into()), ..bot };
    hub.store.save_bot(&asks).unwrap();
    let mut tasks: Value = serde_json::from_str(&hub.store.kv_get("work.a").unwrap()).unwrap();
    tasks.as_array_mut().unwrap().push(json!({"id": "asks", "title": "asks", "brief": "x", "status": "working",
        "order": 2, "createdAt": 0, "startedAt": 1, "thread": "thread-asks", "source": {"kind": "user"}}));
    hub.store.kv_set("work.a", &tasks.to_string()).unwrap();
    let _asks = hub.attach_bot_for_test("thread-asks");
    hub.team.start_turn("thread-asks", 0);
    let to = Message { to: me["address"].as_str().unwrap(), text: "is it done?", reply_to: None };
    crate::chat::team::tests::send_one(hub, "a", "thread-asks", to).await.unwrap();
    let key = claude.key();
    let session = hub.network.sessions.by_key(&hub.store, &key).unwrap();
    for _ in 0..99 {
        crate::chat::team::mailbox::post(hub, &session, Mail::new(None, "someone", "a letter", None)).unwrap();
    }
    let sent = to_work(hub, &claude, "mine", "look", Shape::Result).await;

    // On a thread of its own: a box left locked would keep this test from ever ending.
    let (hub2, runtime) = (hub.clone(), tokio::runtime::Handle::current());
    let (done, stopped) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _in = runtime.enter();
        let _ = done.send(crate::chat::work::stop(&hub2, "a", Some("mine")).is_ok());
    });
    let stopped = stopped.recv_timeout(std::time::Duration::from_secs(20));
    assert_eq!(stopped, Ok(true), "the thread's end never came back from answering its app");
    assert!(reply(hub, &key, sent["requestId"].as_str().unwrap()).is_some(), "its answer is in the mailbox");
    f.shutdown().await;
}

/// The thread's agent turns out, as a turn starts, to have no mode careful enough for a message: this session hears that
/// it failed, not what the thread comes to without it, and the one it sent meanwhile still has its turn.
#[tokio::test]
async fn a_message_its_threads_agent_cant_be_held_to_fails_by_itself() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, _busy) = with_threads(hub).await;
    let first = to_work(hub, &claude, "mine", "look", Shape::Result).await;
    let second = to_work(hub, &claude, "mine", "and here", Shape::Result).await;
    let thread = hub.store.bot("thread-mine").unwrap().unwrap().config;
    let key = claude.key();
    let letter = |sent: &Value| reply(hub, &key, sent["requestId"].as_str().unwrap());
    let cant_hold = |sent: &Value| {
        let entry = sent["entryId"].as_str().unwrap().to_owned();
        asks::cant_hold(hub, &thread, &[entry], true);
        let letter = letter(sent).expect("a letter");
        assert_eq!(letter.status, Some(RequestStatus::Failed), "{letter:?}");
        assert!(letter.body.contains("no mode careful enough"), "{letter:?}");
    };
    cant_hold(&first);
    assert!(letter(&second).is_none(), "its turn is still to come");
    assert!(crate::chat::work::thread_works(&hub.store, "a", "thread-mine"), "the thread goes on for it");
    cant_hold(&second);
    assert!(!crate::chat::work::thread_works(&hub.store, "a", "thread-mine"));
    assert_eq!(hub.assistant.running_of(&key, None).len(), 0);
    f.shutdown().await;
}

/// The bot goes while its threads still owe this session answers: each comes, saying how it ended, whether the thread
/// itself was to answer or its side session.
#[tokio::test]
async fn deleting_the_bot_answers_what_its_threads_still_owed() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, _busy) = with_threads(hub).await;
    let mine = to_work(hub, &claude, "mine", "look", Shape::Result).await;
    let theirs = to_thread(hub, &claude, "theirs", "BLOCK look", Shape::Result).await;
    let key = claude.key();
    let letter = |sent: &Value| reply(hub, &key, sent["requestId"].as_str().unwrap());
    assert!(letter(&mine).is_none() && letter(&theirs).is_none());
    hub.delete_bot("a").unwrap();
    f.until(|| letter(&mine).is_some() && letter(&theirs).is_some()).await;
    for (sent, why) in [(&mine, "deleted with its bot"), (&theirs, "before its side session answered")] {
        let letter = letter(sent).unwrap();
        assert_eq!(letter.status, Some(RequestStatus::Cancelled), "{letter:?}");
        assert!(letter.body.contains(why), "{letter:?}");
    }
    assert_eq!(hub.assistant.running_of(&key, None).len(), 0);
    f.shutdown().await;
}

/// A session takes another address: what the user's rules say about it, as sender and as recipient, holds as before and
/// shows its new address, and a name a rule was made for beforehand isn't its to take.
#[tokio::test]
async fn a_sessions_rules_go_with_it_to_its_new_address() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, codex) = (session(AgentKind::ClaudeCode, "s1"), session(AgentKind::Codex, "t1"));
    for caller in [&claude, &codex] {
        local_call(hub, caller, None, "whoami", &json!({}), Shape::Result).await.unwrap();
    }
    let rules = json!([
        {"from": "session:api-claude", "to": "b", "access": "deny"},
        {"from": "session:api-claude", "to": "*", "access": "read"},
        {"from": "session:*", "to": "api-claude", "access": "deny"},
        {"from": "session:reviewer", "to": "*", "access": "allow"},
    ]);
    crate::access::api::set(hub, &rules, &Value::Null).await.unwrap();
    let named = local_call(hub, &claude, None, "set_name", &json!({"name": "reviewer"}), Shape::Result).await.unwrap();
    assert_eq!(named["address"], "reviewer-2", "a rule names reviewer already");
    let named = local_call(hub, &claude, None, "set_name", &json!({"name": "tester"}), Shape::Result).await.unwrap();
    assert_eq!(named["address"], "tester");

    let refused = async |caller: &Caller, to: &str| {
        let args = json!({"to": to, "text": "hi"});
        local_call(hub, caller, None, SEND, &args, Shape::Result).await.unwrap_err().to_string()
    };
    assert!(refused(&claude, "bot:b").await.contains("isn't open to you"));
    assert!(refused(&claude, "bot:a").await.contains("only to read"));
    assert!(refused(&codex, "bot:tester").await.contains("isn't open to you"));
    let shown: Vec<(String, String)> =
        crate::access::load(&hub.store).into_iter().map(|row| (row.from, row.to)).collect();
    let row = |from: &str, to: &str| (from.to_owned(), to.to_owned());
    assert!(shown.contains(&row("session:tester", "b")) && shown.contains(&row("session:*", "tester")), "{shown:?}");
    let saved = |to: &str| crate::access::api::to_mailbox(hub, to, Level::Auto);
    assert_eq!((saved("api-claude"), saved("tester")), (Level::Deny, Level::Deny), "its mailbox under either address");
    f.shutdown().await;
}

/// The thread a session started stays its own once it takes another address: it steers it, and what the thread comes to
/// goes to its inbox and into the conversation they had.
#[tokio::test]
async fn a_sessions_threads_stay_its_own_at_its_new_address() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, _busy) = with_threads(hub).await;
    let first = to_work(hub, &claude, "mine", "look", Shape::Result).await;
    to_thread(hub, &claude, "mine", "how far is it?", Shape::Result).await;
    let talks = || crate::chat::team::conversation::of(&hub.store, "thread-mine");
    let before = talks();
    assert_eq!(before.len(), 1);

    local_call(hub, &claude, None, "set_name", &json!({"name": "reviewer"}), Shape::Result).await.unwrap();
    let second = to_work(hub, &claude, "mine", "stop at the first one", Shape::Result).await;
    crate::chat::work::stop(hub, "a", Some("mine")).unwrap();
    for sent in [&first, &second] {
        let letter = reply(hub, &claude.key(), sent["requestId"].as_str().unwrap()).expect("a letter");
        assert_eq!(letter.status, Some(RequestStatus::Cancelled), "{letter:?}");
    }
    assert_eq!(talks(), before, "one conversation, under either address");
    let talk = hub.store.bot(&before[0]).unwrap().unwrap().config;
    assert!(talk.name.contains("reviewer"), "{}", talk.name);
    f.shutdown().await;
}

/// The thread a session wrote into was set aside (the host restarted), and the user takes it out of the box before it
/// starts again: the session hears so.
#[tokio::test]
async fn a_thread_taken_out_while_it_waits_again_answers_what_it_still_owed() {
    let f = Fixture::new();
    let hub = &f.hub;
    let (claude, _busy) = with_threads(hub).await;
    let sent = to_work(hub, &claude, "mine", "look", Shape::Result).await;
    let mut tasks: Value = serde_json::from_str(&hub.store.kv_get("work.a").unwrap()).unwrap();
    let mine = tasks.as_array_mut().unwrap().iter_mut().find(|t| t["id"] == "mine").unwrap();
    (mine["status"], mine["thread"]) = ("waiting".into(), Value::Null);
    hub.store.kv_set("work.a", &tasks.to_string()).unwrap();
    crate::chat::work::drop_task(hub, "a", "mine").unwrap();
    let letter = reply(hub, &claude.key(), sent["requestId"].as_str().unwrap()).expect("a letter");
    assert_eq!(letter.status, Some(RequestStatus::Cancelled), "{letter:?}");
    assert!(letter.body.contains("was stopped"), "{letter:?}");
    f.shutdown().await;
}
