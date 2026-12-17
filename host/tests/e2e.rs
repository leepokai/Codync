//! End to end: a real `codync-host serve` driving a scripted ACP agent
//! (`fake_agent.py`) through a full turn with an approval in the middle.

#[path = "e2e/wire_shape.rs"]
mod wire_shape;

/// The host's wire crypto doubles as this test's device implementation.
#[path = "../src/remote/crypto.rs"]
#[expect(dead_code, reason = "the test uses only the device side of the host's crypto")]
mod crypto;

use ed25519_dalek::SigningKey;
use futures::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Host {
    child: Child,
    base: String,
    token: String,
    home: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        common::stop(&mut self.child);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// A device certificate as the cloud signs it (`cloud/src/certificate.ts`), with the test host's trusted key.
fn test_certificate(device_key: &str, user_id: &str) -> Value {
    let exp =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("the clock is past 1970").as_millis()
            + 60_000;
    let payload = json!({"v": 1, "deviceKey": device_key, "userId": user_id, "email": "kevin@example.com", "exp": exp})
        .to_string();
    let key = SigningKey::from_bytes(&common::TEST_CLOUD_SEED);
    let sig = crypto::sign(&key, format!("codync/device-cert/v1\n{payload}").as_bytes());
    json!({"payload": payload, "sig": crypto::b64(&sig)})
}

async fn start_host() -> Host {
    let home = std::env::temp_dir().join(format!("codync-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).expect("create the test folder");
    let (child, base) = common::serve(&home).await;
    let token = std::fs::read_to_string(home.join("token")).expect("read the file").trim().to_owned();
    Host { child, base, token, home }
}

impl Host {
    async fn call(&self, method: &str, body: Value) -> Value {
        let res = reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .expect("the request reaches the server");
        let status = res.status();
        let v: Value = res.json().await.expect("the response is JSON");
        assert!(status.is_success(), "{method} failed: {v}");
        v
    }

    /// Polls the bot's history until `pred` matches an entry.
    async fn wait_for(&self, bot: &str, pred: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let h = self.call("history", json!({"botId": bot})).await;
            if let Some(e) = h["entries"].as_array().expect("entries is a list").iter().rev().find(|e| pred(e)) {
                return e.clone();
            }
            assert!(Instant::now() < deadline, "timed out; history: {h}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

#[tokio::test]
async fn health_names_this_binary() {
    let host = start_host().await;
    let health: Value = reqwest::get(format!("{}/health", host.base)).await.unwrap().json().await.unwrap();
    assert!(health["binaryHash"].as_str().is_some_and(|hash| hash.len() == 64));
    // The apps compare it with the path they resolve, which on Windows has no `\\?\` prefix.
    let exe = std::fs::canonicalize(env!("CARGO_BIN_EXE_codync-host")).unwrap();
    let exe = exe.to_str().unwrap();
    assert_eq!(health["binaryPath"], exe.strip_prefix(r"\\?\").unwrap_or(exe));
}

#[tokio::test]
async fn readiness_needs_this_homes_token() {
    use axum::http::{HeaderMap, StatusCode};
    use axum::{Router, routing::get};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().route(
        "/events",
        get(|headers: HeaderMap| async move {
            if headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer listener-token") {
                StatusCode::OK
            } else {
                StatusCode::UNAUTHORIZED
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let home = std::env::temp_dir().join(format!("codync-readiness-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    assert!(common::ready(&base, &home).await.is_err(), "a foreign listener does not make a new home ready");
    std::fs::write(home.join("token"), "different-token").unwrap();
    assert!(common::ready(&base, &home).await.is_err(), "an existing token from a restart must match the listener");
    std::fs::write(home.join("token"), "listener-token").unwrap();
    assert!(common::ready(&base, &home).await.is_ok());
    server.abort();
    std::fs::remove_dir_all(home).unwrap();
}

// SIGTERM is Unix only; Windows stops the host by ending its process.
#[cfg(unix)]
#[tokio::test]
async fn termination_exits_with_an_open_event_stream() {
    let mut host = start_host().await;
    let stream =
        reqwest::Client::new().get(format!("{}/events", host.base)).bearer_auth(&host.token).send().await.unwrap();
    assert!(stream.status().is_success());
    assert!(Command::new("/bin/kill").args(["-TERM", &host.child.id().to_string()]).status().unwrap().success());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = host.child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline, "open SSE prevented host shutdown");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(stream);
}

#[tokio::test]
async fn turn_with_approval_reaches_a_final_reply() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_agent.py");
    let bot = host
        .call(
            "createBot",
            json!({
                "name": "Tester", "backend": "custom", "command": common::python_agent(&agent),
                "cwd": host.home.to_string_lossy(),
            }),
        )
        .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;
    // Retrying with the same nonce must not queue a second turn.
    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;

    let card = host.wait_for(&bot, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    assert_eq!(card["data"]["title"], "Edit a.txt");
    // What the apps decode, field for field.
    let shown =
        |data: &Value, keys: &[&str]| keys.iter().map(|k| ((*k).to_owned(), data.get(*k).cloned())).collect::<Vec<_>>();
    let card_keys = ["title", "toolKind", "command", "detail", "diffs", "options", "status", "selected"];
    assert_eq!(
        shown(&card["data"], &card_keys),
        shown(
            // The request leaves out the change; the tool call's own update named it.
            &json!({"title": "Edit a.txt", "toolKind": "edit", "command": "sed -i s/x/y/ a.txt", "detail": "",
                "diffs": [{"path": "a.txt", "added": 1, "removed": 1, "isNew": false, "startLine": 1,
                    "patch": "-x\n+y\n"}], "status": "pending", "selected": null, "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "always", "name": "Always", "kind": "allow_always"},
                    {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}),
            &card_keys
        )
    );
    let bots = common::snapshot(&host.base, &host.token).await;
    assert_eq!(common::bot(&bots, &bot)["status"], "needsYou");

    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let reply = host.wait_for(&bot, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert!(reply["data"]["text"].as_str().unwrap().contains("\"allow\""), "{reply}");

    // The narration before the tool call stays out of the chat.
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().unwrap();
    let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count();
    assert_eq!(finals, 1);
    assert_eq!(entries.iter().filter(|e| e["kind"] == "user").count(), 1);
    let tool = entries.iter().find(|e| e["kind"] == "tool").unwrap();
    assert_eq!(tool["data"]["status"], "completed");
    assert_eq!(tool["data"]["diffs"][0]["added"], 1);
    let tool_keys = ["toolCallId", "title", "toolKind", "status", "output", "locations"];
    assert_eq!(
        shown(&tool["data"], &tool_keys),
        shown(
            &json!({"toolCallId": "t1", "title": "Edit a.txt", "toolKind": "edit", "status": "completed", "output": "",
                "locations": null}),
            &tool_keys
        )
    );
    // A subagent's call names its launch, and the launch reports what the subagent did.
    let data_of = |id: &str| &entries.iter().find(|e| e["data"]["toolCallId"] == id).unwrap()["data"];
    assert_eq!((&data_of("c1")["parent"], &data_of("c1")["bookkeeping"]), (&json!("a1"), &json!(false)));
    // Handing its report back is the subagent's plumbing, left out of the working steps.
    assert_eq!((&data_of("h1")["parent"], &data_of("h1")["bookkeeping"]), (&json!("a1"), &json!(true)));
    assert_eq!(
        data_of("a1")["subagent"],
        json!({"kind": "general-purpose", "model": "claude-opus-5-5", "background": false, "tokens": 42310,
            "toolUses": 1, "durationMs": 6287})
    );
    assert_eq!((tool["data"].get("parent"), tool["data"].get("subagent")), (None, None));
    let plan = entries.iter().find(|e| e["kind"] == "plan").unwrap();
    assert_eq!(plan["data"]["entries"], json!([{"content": "edit", "status": "completed", "priority": "high"}]));
    assert_eq!(plan["data"]["author"], bot.as_str());

    let synced = common::snapshot(&host.base, &host.token).await;
    assert_eq!(common::bot(&synced, &bot)["status"], "idle");
    assert_eq!(common::bot(&synced, &bot)["unread"], 1);
}

/// "Always allow" on a card is remembered on the bot, not only in the asking session: the next turn's same
/// request is answered without a card, until the user revokes the grant and it asks again.
#[tokio::test]
async fn an_always_allowed_command_reaches_later_turns_until_revoked() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_agent.py");
    let bot = host
        .call(
            "createBot",
            json!({
                "name": "Tester", "backend": "custom", "command": common::python_agent(&agent),
                "cwd": host.home.to_string_lossy(),
            }),
        )
        .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let entries =
        || async { host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("history").clone() };
    let finals =
        |entries: &[Value]| entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true).count();
    let cards = |entries: &[Value]| entries.iter().filter(|e| e["kind"] == "permission").count();
    let grants = || async {
        let bots = common::snapshot(&host.base, &host.token).await;
        // The host omits the field while the bot has no grants.
        common::bot(&bots, &bot)["alwaysAllowedCommands"].as_array().cloned().unwrap_or_default()
    };

    // First turn: the card comes, and "always" is picked.
    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "a1"})).await;
    let card = host.wait_for(&bot, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "always"})).await;

    // The host remembers the exact command on the bot, and the turn finishes.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let grants = grants().await;
        if grants.len() == 1 {
            assert_eq!(grants[0]["backend"], "custom");
            assert_eq!(grants[0]["command"], "sed -i s/x/y/ a.txt");
            break;
        }
        assert!(Instant::now() < deadline, "the always-allow was never remembered: {grants:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let history = entries().await;
        if finals(&history) >= 1 {
            break;
        }
        assert!(Instant::now() < deadline, "the first turn never finished");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Second turn: the same request is answered from the grant — a reply, and still only the one card.
    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "a2"})).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let history = entries().await;
        if finals(&history) >= 2 {
            assert_eq!(cards(&history), 1, "no second card for a remembered command: {history:?}");
            break;
        }
        assert!(Instant::now() < deadline, "the second turn never finished: {history:?}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Revoking the grant makes the command ask again.
    host.call(
        "revokeAlwaysAllowedCommand",
        json!({"botId": bot, "backend": "custom", "command": "sed -i s/x/y/ a.txt"}),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if grants().await.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "the grant was never revoked");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "a3"})).await;
    let card = host
        .wait_for(&bot, |e| {
            e["kind"] == "permission" && e["data"]["status"] == "pending" && e["data"]["selected"].is_null()
        })
        .await;
    assert_eq!(card["data"]["command"], "sed -i s/x/y/ a.txt");
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if finals(&entries().await) >= 3 {
            break;
        }
        assert!(Instant::now() < deadline, "the third turn never finished");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_deleted_bots_card_leaves_the_groups_badge() {
    // Issue #366: the card sits in the group's chat, which outlives the bot that asked.
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_agent.py");
    let asking = json!({
        "name": "Tester", "backend": "custom", "command": common::python_agent(&agent),
        "cwd": host.home.to_string_lossy(),
    });
    let bot = host.call("createBot", asking).await["bot"]["id"].as_str().unwrap().to_owned();
    let group = host.call("createBot", json!({"name": "Group", "kind": "group", "members": [bot]})).await;
    let group = group["bot"]["id"].as_str().unwrap().to_owned();
    let waiting = async || common::bot(&common::snapshot(&host.base, &host.token).await, &group)["waiting"].clone();

    host.call("send", json!({"botId": group, "text": "@Tester go"})).await;
    let card = host.wait_for(&group, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    assert_eq!(waiting().await, 1);

    host.call("deleteBot", json!({"botId": bot})).await;
    host.wait_for(&group, |e| e["id"] == card["id"] && e["data"]["status"] == "expired").await;
    assert_eq!(waiting().await, 0);
}

#[tokio::test]
async fn sent_messages_are_the_reply() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_agent.py");
    let bot = host
        .call(
            "createBot",
            json!({
                "name": "Tester", "backend": "custom", "command": common::python_agent(&agent),
                "cwd": host.home.to_string_lossy(),
            }),
        )
        .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let send = |text: &str| json!({"botId": bot, "name": "send_message", "arguments": {"text": text}});

    // Before its agent ever ran there's no one to talk to.
    let idle = reqwest::Client::new()
        .post(format!("{}/api/chatCall", host.base))
        .bearer_auth(&host.token)
        .json(&send("hello?"))
        .send()
        .await
        .unwrap();
    assert!(!idle.status().is_success());

    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;
    let card = host.wait_for(&bot, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    // Mid-turn (the agent waits on the approval), each message is its own chat bubble at once.
    host.call("chatCall", send("Found it.")).await;
    host.call("chatCall", send("Fixing the typo now.")).await;
    let first = host.wait_for(&bot, |e| e["kind"] == "agent" && e["data"]["text"] == "Found it.").await;
    assert_eq!(first["data"]["final"], true);
    // `reply_to` quotes a message of the chat above the bot's (issue #402); one it can't quote still goes out, unquoted.
    let asked = host.wait_for(&bot, |e| e["kind"] == "user").await;
    let quoting = |text: &str, id: &Value| json!({"botId": bot, "name": "send_message", "arguments": {"text": text, "reply_to": id}});
    let answer = host.call("chatCall", quoting("About that:", &asked["id"])).await;
    assert!(answer.get("warning").is_none(), "{answer}");
    let quoted = host.wait_for(&bot, |e| e["kind"] == "agent" && e["data"]["text"] == "About that:").await;
    assert_eq!(quoted["data"]["replyTo"], json!({"id": asked["id"], "author": "user", "text": "go"}));
    let answer = host.call("chatCall", quoting("Unquoted.", &json!("no-such-message"))).await;
    assert!(answer["warning"].as_str().is_some_and(|w| w.contains("no-such-message")), "{answer}");
    let unquoted = host.wait_for(&bot, |e| e["kind"] == "agent" && e["data"]["text"] == "Unquoted.").await;
    assert!(unquoted["data"]["replyTo"].is_null());

    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    while common::bot(&common::snapshot(&host.base, &host.token).await, &bot)["status"] != "idle" {
        assert!(Instant::now() < deadline, "turn didn't finish");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // What the agent wrote as its reply stays in the trace.
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().unwrap();
    assert!(entries.iter().any(|e| e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Done"))));
    let finals: Vec<&str> = entries
        .iter()
        .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
        .map(|e| e["data"]["text"].as_str().unwrap())
        .collect();
    assert_eq!(finals, ["Found it.", "Fixing the typo now.", "About that:", "Unquoted."]);

    // Work the agent goes on with after its turn (a background subagent) still reaches the user.
    host.call("chatCall", quoting("The background check passed.", &asked["id"])).await;
    let late =
        host.wait_for(&bot, |e| e["kind"] == "agent" && e["data"]["text"] == "The background check passed.").await;
    assert_eq!((&late["data"]["final"], &late["data"]["author"]), (&json!(true), &json!(bot)));
    assert_eq!(late["data"]["replyTo"]["id"], asked["id"], "a background result quotes too");
}

#[tokio::test]
async fn rejects_requests_without_the_token() {
    let host = start_host().await;
    let res = reqwest::Client::new().post(format!("{}/api/hello", host.base)).json(&json!({})).send().await.unwrap();
    assert_eq!(res.status(), 401);
    let res = reqwest::Client::new()
        .post(format!("{}/api/hello", host.base))
        .bearer_auth("wrong")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A phone talking to the host over the direct E2E channel.
struct Phone {
    ws: Ws,
    sealer: crypto::Sealer,
    opener: crypto::Opener,
}

enum Frame {
    Inner(Value),
    Closed(u16),
}

impl Phone {
    /// Connects and completes the handshake, verifying the host against the pinned `sk`.
    async fn connect(host: &Host, key: &SigningKey, sk: &[u8; 32], pair: bool) -> Self {
        let url = format!("{}/channel?v=1", host.base.replace("http://", "ws://"));
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.expect("connect the WebSocket");
        let cid = crypto::computer_id_raw(sk);
        let dk = key.verifying_key().to_bytes();
        let ek = crypto::KemSecret::generate();
        let ek_pub = ek.public();
        let n = crypto::random::<32>();
        let sig = crypto::sign(key, &crypto::hs1_input(&cid, &dk, &ek_pub, &n));
        let hello = json!({"t": "hello", "v": 2, "dk": crypto::b64(&dk), "ek": crypto::b64(&ek_pub),
            "n": crypto::b64(&n), "sig": crypto::b64(&sig), "pair": pair});
        ws.send(hello.to_string().into()).await.expect("send on the WebSocket");
        let welcome: Value = serde_json::from_str(
            ws.next()
                .await
                .expect("the host answers")
                .expect("read the welcome")
                .to_text()
                .expect("the welcome is text"),
        )
        .expect("valid JSON");
        assert_eq!(welcome["t"], "welcome", "{welcome}");
        let ct =
            crypto::unb64(welcome["ct"].as_str().expect("ct is a string")).expect("the host's welcome is well formed");
        let th = crypto::transcript_hash(&cid, &dk, &ek_pub, &n, &ct);
        crypto::verify(
            sk,
            &th,
            &crypto::unb64_n(welcome["sig"].as_str().expect("sig is a string"))
                .expect("the host's welcome is well formed"),
        )
        .expect("the host's welcome is well formed");
        let keys = crypto::channel_keys(&ek.decapsulate(&ct).expect("the key exchange succeeds"), &th);
        Self { ws, sealer: crypto::Sealer::new(keys.d2h), opener: crypto::Opener::new(keys.h2d, 16 << 20) }
    }

    async fn send(&mut self, v: Value) {
        for f in self.sealer.seal(v.to_string().as_bytes()).expect("seal the frame") {
            self.ws.send(f.to_string().into()).await.expect("send on the WebSocket");
        }
    }

    async fn recv(&mut self) -> Frame {
        use tokio_tungstenite::tungstenite::Message;
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(20), self.ws.next()).await.expect("host answers");
            match msg.expect("the stream stays open").expect("read the next WebSocket message") {
                Message::Text(t) => {
                    let f: Value = serde_json::from_str(t.as_str()).expect("valid JSON");
                    if let Some(bytes) = self.opener.open(&f).expect("open the host's frame") {
                        return Frame::Inner(serde_json::from_slice(&bytes).expect("valid JSON"));
                    }
                }
                Message::Close(c) => return Frame::Closed(c.map_or(1005, |c| c.code.into())),
                _ => {}
            }
        }
    }

    async fn inner(&mut self) -> Value {
        match self.recv().await {
            Frame::Inner(v) => v,
            Frame::Closed(code) => panic!("closed with {code}"),
        }
    }

    async fn call(&mut self, id: u64, m: &str, b: Value) -> Value {
        self.send(json!({"id": id, "m": m, "b": b})).await;
        loop {
            let v = self.inner().await;
            if v["id"] == id && v.get("ev").is_none() {
                assert!(v["ok"].is_object(), "{m}: {v}");
                return v["ok"].clone();
            }
        }
    }
}

fn query_param(url: &str, name: &str) -> String {
    url.split(['?', '&'])
        .find_map(|p| p.strip_prefix(&format!("{name}=")))
        .expect("the URL has the parameter")
        .to_owned()
}

#[tokio::test]
async fn phone_pairs_and_chats_over_the_direct_channel() {
    if Command::new(common::python()).arg("--version").output().is_err() {
        eprintln!("skipping: Python not available");
        return;
    }
    let host = start_host().await;
    let old = tokio_tungstenite::connect_async(format!("{}/channel?v=2", host.base.replace("http://", "ws://"))).await;
    let Err(tokio_tungstenite::tungstenite::Error::Http(res)) = old else {
        panic!("an unknown version must be refused")
    };
    assert_eq!(res.status(), 426);

    let qr = host.call("pairing", json!({})).await;
    let url = qr["pairingUrl"].as_str().unwrap();
    let sk: [u8; 32] = crypto::unb64_n(&query_param(url, "sk")).unwrap();
    assert_eq!(query_param(url, "id"), crypto::computer_id(&sk));
    let key = SigningKey::from_bytes(&crypto::random());

    let mut phone = Phone::connect(&host, &key, &sk, true).await;
    let code = query_param(url, "code");
    let certificate = test_certificate(&crypto::b64(key.verifying_key().as_bytes()), "user_1");
    phone
        .send(json!({"id": 1, "m": "pair", "b": {"code": code, "name": "Test iPhone", "platform": "ios", "certificate": certificate}}))
        .await;
    // A computer in no account asks first; the test answers for it.
    let request = loop {
        let list = host.call("pairingRequests", json!({})).await;
        if let Some(r) = list["requests"].as_array().and_then(|r| r.first()) {
            break r.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(request["deviceName"], "Test iPhone");
    host.call("decidePairing", json!({"requestId": request["requestId"], "approve": true})).await;
    assert_eq!(phone.inner().await["ok"]["computerId"], crypto::computer_id(&sk));
    assert!(matches!(phone.recv().await, Frame::Closed(4100)));

    let mut phone = Phone::connect(&host, &key, &sk, false).await;
    let hello = phone.call(1, "hello", json!({})).await;
    // The mailbox key comes only over the channel: the QR has no room for an X-Wing key.
    assert!(!url.contains("&bk="), "{url}");
    let box_key = crypto::unb64(hello["boxKey"].as_str().expect("hello names the box key")).expect("base64url");
    crypto::check_kem_public(&box_key).expect("the box key is an X-Wing key");
    // Phones check themselves against it (docs/reference/compatibility.md).
    assert!(hello["minApp"].as_str().is_some_and(|v| !v.is_empty()));
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_agent.py");
    let bot = phone
        .call(
            2,
            "createBot",
            json!({
                "name": "Tester", "backend": "custom", "command": common::python_agent(&agent),
                "cwd": host.home.to_string_lossy(), "mode": "approveAll",
            }),
        )
        .await["bot"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    phone.send(json!({"id": 3, "sub": "events", "b": {"since": 0, "client": "ios"}})).await;
    assert_eq!(phone.inner().await["ev"]["type"], "hello");
    phone.call(4, "send", json!({"botId": bot, "text": "go", "clientNonce": "n1"})).await;
    loop {
        let v = phone.inner().await;
        let e = &v["ev"]["entry"];
        if v["id"] == 3 && e["kind"] == "agent" && e["data"]["final"] == true {
            assert!(e["data"]["text"].as_str().unwrap().starts_with("Done"), "{e}");
            break;
        }
    }

    let devices = host.call("devices", json!({})).await;
    assert_eq!(devices["devices"][0]["name"], "Test iPhone");
    assert_eq!(devices["devices"][0]["connected"], true);
}

#[tokio::test]
async fn own_folders_are_unique_persistent_and_optional() {
    let host = start_host().await;
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/workspace_agent.py");
    let first = host
        .call("createBot", json!({"name": "One", "backend": "custom", "command": common::python_agent(&agent)}))
        .await;
    let second = host.call("createBot", json!({"name": "Two", "backend": "claude", "cwd": ""})).await;
    let first = &first["bot"];
    let second = &second["bot"];
    let dir = PathBuf::from(first["cwd"].as_str().unwrap());
    assert_eq!(dir, host.home.join("bots").join(first["id"].as_str().unwrap()).join("workspace"));
    assert!(dir.is_dir());
    assert_ne!(first["cwd"], second["cwd"]);
    assert_eq!(first["managedWorkspace"], true);
    host.call("send", json!({"botId": first["id"], "text": "verify"})).await;
    host.wait_for(first["id"].as_str().unwrap(), |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    let execution: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("execution.json")).unwrap()).unwrap();
    assert_eq!(
        std::fs::canonicalize(execution["process"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(&dir).unwrap()
    );
    assert_eq!(execution["session"], first["cwd"]);
    std::fs::write(dir.join("keep.txt"), "persistent output").unwrap();
    let renamed = host.call("updateBot", json!({"id": first["id"], "name": "Renamed", "cwd": ""})).await;
    assert_eq!(renamed["bot"]["cwd"], first["cwd"]);
    let project = host.home.join("project");
    std::fs::create_dir(&project).unwrap();
    // An older app's folder picker: the folder becomes the first project, and the bot stays in its own folder.
    let explicit = host.call("updateBot", json!({"id": first["id"], "cwd": project})).await;
    assert_eq!((&explicit["bot"]["cwd"], &explicit["bot"]["projects"]), (&first["cwd"], &json!([project])));
    assert_eq!(explicit["bot"]["managedWorkspace"], true);
    let restored = host.call("updateBot", json!({"id": first["id"], "cwd": ""})).await;
    assert_eq!(restored["bot"]["cwd"], first["cwd"]);
    assert_eq!(std::fs::read_to_string(dir.join("keep.txt")).unwrap(), "persistent output");
    host.call("deleteBot", json!({"botId": first["id"]})).await;
    assert!(dir.join("keep.txt").is_file(), "deleting a bot must retain its files");
    let group = host.call("createBot", json!({"name": "Group", "kind": "group", "members": [second["id"]]})).await;
    assert_eq!(group["bot"]["cwd"], "");
    assert_eq!(group["bot"]["managedWorkspace"], false);
}
