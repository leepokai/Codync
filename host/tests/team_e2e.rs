//! A real host and built-in MCP process, with deterministic ACP agents instead
//! of paid providers. Exercises discovery, messages, approval and the reply's way back.

#![expect(clippy::unwrap_used, clippy::expect_used, reason = "test code: a panic is the failure report")]

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;

/// How long a team flow may take: a chain of 8 handoffs each way runs close to 20 s on Windows CI.
const FLOW: Duration = Duration::from_mins(1);

struct Host {
    child: Child,
    home: PathBuf,
    base: String,
    token: String,
}

impl Drop for Host {
    fn drop(&mut self) {
        common::stop(&mut self.child);
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

impl Host {
    async fn start() -> Self {
        let home = std::env::temp_dir().join(format!("codync-team-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).expect("create the test folder");
        let (child, base) = common::serve(&home).await;
        let mut host = Self { child, home, base, token: String::new() };
        std::fs::read_to_string(host.home.join("token")).expect("read the file").trim().clone_into(&mut host.token);
        host
    }

    async fn call(&self, method: &str, body: Value) -> Value {
        let response = reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            // As long as `common::host`'s: on a busy machine (parallel tests) `createBot` alone can take over 10 s.
            .timeout(Duration::from_mins(2))
            .send()
            .await
            .expect("the request reaches the server");
        let status = response.status();
        let value: Value = response.json().await.expect("the response is JSON");
        assert!(status.is_success(), "{method}: {value}");
        value
    }

    async fn bot(&self, name: &str) -> String {
        self.bot_on(name, "custom").await
    }

    /// A bot on the scripted agent standing in for `backend`, whose usage the host reads as that agent's.
    async fn bot_on(&self, name: &str, backend: &str) -> String {
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        let result = self
            .call(
                "createBot",
                json!({
                    "name": name, "backend": backend, "notify": false,
                    "command": common::python_agent(&agent),
                }),
            )
            .await;
        result["bot"]["id"].as_str().expect("id is a string").to_owned()
    }

    // A chain runs in the bots' boxes, and each hop there starts a fresh agent process: a whole chain needs a minute
    // on a loaded Windows runner, not the 20 s the chat queue took.
    async fn wait_for(&self, bot: &str, predicate: impl Fn(&Value) -> bool) -> Value {
        match tokio::time::timeout(FLOW, async {
            loop {
                let history = self.call("history", json!({"botId": bot})).await;
                if let Some(entry) =
                    history["entries"].as_array().expect("entries is a list").iter().find(|e| predicate(e))
                {
                    return entry.clone();
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        {
            Ok(entry) => entry,
            Err(elapsed) => panic!("{} ({elapsed})", self.team_timeout("team flow did not finish").await),
        }
    }

    async fn wait_finished(&self) -> Value {
        match tokio::time::timeout(FLOW, async {
            loop {
                let sync = common::snapshot(&self.base, &self.token).await;
                let mut notices = sync["entries"]
                    .as_array()
                    .expect("entries is a list")
                    .iter()
                    .filter(|e| e["data"]["delegationId"].is_string());
                if sync["bots"].as_array().expect("bots is a list").iter().all(|b| b["status"] == "idle")
                    && notices.all(|e| e["data"]["status"] == "completed")
                {
                    return sync;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        {
            Ok(sync) => sync,
            Err(elapsed) => {
                panic!("{} ({elapsed})", self.team_timeout("team flow did not release its turns and notices").await)
            }
        }
    }

    /// What a Windows timeout could not tell apart: idle bots with a notice stuck short of completed, or a slow poll
    /// that had already finished.
    async fn team_timeout(&self, what: &str) -> String {
        let sync = common::snapshot(&self.base, &self.token).await;
        let bots: Vec<String> = sync["bots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|bot| {
                format!(
                    "{} status={}",
                    bot["name"].as_str().unwrap_or(bot["id"].as_str().unwrap_or("?")),
                    bot["status"].as_str().unwrap_or("?")
                )
            })
            .collect();
        let notices: Vec<String> = sync["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["data"]["delegationId"].is_string())
            .map(|entry| {
                format!(
                    "{} status={}",
                    entry["data"]["delegationId"].as_str().unwrap_or("?"),
                    entry["data"]["status"].as_str().unwrap_or("?")
                )
            })
            .collect();
        let last_rev = sync["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["rev"].as_i64().or_else(|| entry["seq"].as_i64()))
            .max();
        format!(
            "{what}\nbots: {bots:?}\nnotices: {notices:?}\nlast entry revision: {last_rev:?}\nsnapshot rev: {}",
            sync["rev"]
        )
    }

    fn fixture_log(&self, bot: &str, file: &str) -> Vec<Value> {
        std::fs::read_to_string(common::folder(&self.home, bot).join(file))
            .expect("read the file")
            .lines()
            .map(|line| serde_json::from_str(line).expect("valid JSON"))
            .collect()
    }
}

fn finals(history: &Value) -> Vec<&str> {
    history["entries"]
        .as_array()
        .expect("entries is a list")
        .iter()
        .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
        .map(|e| e["data"]["text"].as_str().expect("text is a string"))
        .collect()
}

#[tokio::test]
async fn a_bot_messages_another_and_relays_its_reply_to_the_user() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.bot("reviewer").await;
    // Answers in its chat, not in its box (`work_e2e` has that): these are about the chat's own queue and trace.
    host.call("updateBot", json!({"id": reviewer, "manageTeam": true})).await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE {reviewer}")})).await;
    let permission = host.wait_for(&reviewer, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    // The lead didn't wait: its turn ended as soon as the request was queued.
    let queued = host.wait_for(&lead, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(queued["data"]["text"], "Message queued");
    // Stopping the sender leaves the recipient's approval and the accepted request alone.
    host.call("stop", json!({"botId": lead})).await;
    host.call("respondPermission", json!({"entryId": permission["id"], "optionId": "allow"})).await;
    let relayed = host
        .wait_for(&lead, |e| {
            e["kind"] == "agent" && e["data"]["final"] == true && e["data"]["text"] != "Message queued"
        })
        .await;
    assert_eq!(relayed["data"]["text"], "Relayed: reply: PERMISSION review the changes");
    let sync = host.wait_finished().await;
    let requests: Vec<_> =
        sync["entries"].as_array().unwrap().iter().filter(|e| e["data"]["delegationId"].is_string()).collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["data"]["delegationId"], requests[1]["data"]["delegationId"]);
    for entry in &requests {
        assert_eq!(entry["kind"], "notice");
        assert_eq!(entry["data"]["sourceBotId"], lead);
        assert_eq!(entry["data"]["targetBotId"], reviewer);
        assert_eq!(entry["data"]["status"], "completed");
        assert_eq!(entry["data"]["botMessage"]["reply"], "reply: PERMISSION review the changes");
    }
    let conversation = host.call("botConversation", json!({"botId": lead, "peerId": reviewer})).await;
    assert_eq!(conversation["entries"].as_array().unwrap().len(), 1);
    let recipient_history = host.call("history", json!({"botId": reviewer})).await;
    assert_eq!(finals(&recipient_history), Vec::<&str>::new(), "the answer is the lead's, not the reviewer's chat's");
    assert!(recipient_history["entries"].as_array().unwrap().iter().all(|e| e["kind"] != "user"));
    assert!(
        recipient_history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "agent" && e["data"]["text"] == "reply: PERMISSION review the changes"),
        "the reply remains available in the trace"
    );
    let lead_history = host.call("history", json!({"botId": lead})).await;
    assert_eq!(finals(&lead_history), ["Message queued", "Relayed: reply: PERMISSION review the changes"]);
    let prompts = host.fixture_log("lead", "prompts.jsonl");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].as_str().unwrap().contains("[Codync: reviewer replied to your message_bot request"));
}

#[tokio::test]
async fn a_bot_request_answers_the_sender_and_never_the_user() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.bot("reviewer").await;
    // Answers in its chat, not in its box (`work_e2e` has that): these are about the chat's own queue and trace.
    host.call("updateBot", json!({"id": reviewer, "manageTeam": true})).await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&lead, |e| e["kind"] == "agent" && e["data"]["text"] == "Relayed: Answer for the requesting bot")
        .await;
    host.wait_finished().await;
    for bot in [&lead, &reviewer] {
        let history = host.call("history", json!({"botId": bot})).await;
        let notices: Vec<_> = history["entries"].as_array().unwrap().iter().filter(|e| e["kind"] == "notice").collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0]["data"]["status"], "completed");
        assert!(notices[0]["data"]["text"].as_str().unwrap().contains("Answer for the requesting bot"));
        assert!(!history["entries"].as_array().unwrap().iter().any(|e| e["data"]["text"] == "Report for the user"));
        if bot == &reviewer {
            assert_eq!(finals(&history), Vec::<&str>::new());
        }
    }
}

#[tokio::test]
async fn user_report_queued_behind_a_request_is_delivered_in_the_recipient_chat() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.bot("reviewer").await;
    // Answers in its chat, not in its box (`work_e2e` has that): these are about the chat's own queue and trace.
    host.call("updateBot", json!({"id": reviewer, "manageTeam": true})).await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE {reviewer}")})).await;
    let permission = host.wait_for(&reviewer, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    host.call("send", json!({"botId": reviewer, "text": "REPORT"})).await;
    host.call("respondPermission", json!({"entryId": permission["id"], "optionId": "allow"})).await;
    host.wait_for(&reviewer, |e| {
        e["kind"] == "agent" && e["data"]["final"] == true && e["data"]["text"] == "Second report for the user"
    })
    .await;
    host.wait_for(&lead, |e| e["data"]["text"] == "Relayed: reply: PERMISSION review the changes").await;
    let sync = host.wait_finished().await;
    // The request's limits were its turn's: the user's own turn after it reports as usual.
    let entries: Vec<_> = sync["entries"].as_array().unwrap().iter().filter(|e| e["botId"] == reviewer).collect();
    let reports: Vec<_> = entries
        .iter()
        .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
        .map(|e| e["data"]["text"].as_str().unwrap())
        .collect();
    assert_eq!(reports, ["Report for the user", "Second report for the user"]);
    assert!(entries.iter().any(|e| {
        e["kind"] == "agent" && e["data"]["final"] != true && e["data"]["text"] == "Private completion trace"
    }));
    let prompts = host.fixture_log("reviewer", "prompts.jsonl");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].as_str().unwrap().contains("Your final reply goes back to lead"));
    assert_eq!(prompts[1], "REPORT");
    assert_eq!(host.fixture_log("reviewer", "sessions.jsonl").len(), 1, "the existing session must be reused");
}

#[tokio::test]
async fn message_ping_pong_has_no_hop_limit_and_pauses_near_the_usage_limit() {
    let host = Host::start().await;
    let first = host.bot_on("first", "claude").await;
    let second = host.bot("second").await;
    for (name, target) in [("first", &second), ("second", &first)] {
        std::fs::write(common::folder(&host.home, name).join("handoff.json"), json!({"target": target}).to_string())
            .unwrap();
    }
    // `first` passes the chain on from each reply turn and `second` hands it back: with no usage reading nothing
    // stops it, well past the 8 handoffs that once did (#617).
    host.call("send", json!({"botId": first, "text": "CHAIN"})).await;
    let handoffs = || async {
        let sync = common::snapshot(&host.base, &host.token).await;
        sync["entries"].as_array().unwrap().iter().filter(|e| e["data"]["delegationId"].is_string()).count()
    };
    common::eventually("the chain went on past 8 handoffs", FLOW, async || handoffs().await >= 12 * 2).await;
    // With the brake off (the default) `first`'s plan at 95% stops nothing; turned on, it pauses its next reply turn.
    common::claude_statusline(&host.base, &host.token, 95.0).await;
    let past = handoffs().await;
    common::eventually("the chain went on past 90% with the brake off", FLOW, async || handoffs().await >= past + 4)
        .await;
    host.call("updateBot", json!({"id": first, "pauseNearLimit": true})).await;
    let paused = host
        .wait_for(&first, |e| {
            e["kind"] == "agent" && e["data"]["text"].as_str().is_some_and(|s| s.contains("near its usage limit"))
        })
        .await;
    assert!(paused["data"]["text"].as_str().unwrap().contains("Chain stopped"));
    let sync = host.wait_finished().await;
    let entries = sync["entries"].as_array().unwrap();
    let completed = entries.iter().find(|e| e["id"] == paused["id"]).expect("completed pause entry");
    assert_eq!(completed["data"]["final"], true, "a reply turn answers the user");
    // The paused chain left the user one Continue notice, which sends `first` "Continue" as the user's message.
    let continues: Vec<_> = entries.iter().filter(|e| e["data"]["continueChain"] == true).collect();
    assert_eq!(continues.len(), 1, "one notice a paused chain");
    let sent = host.call("continueChain", json!({"entryId": continues[0]["id"]})).await;
    assert_eq!(sent["entry"]["kind"], "user");
    assert_eq!(sent["entry"]["data"]["text"], "Continue");
    host.wait_finished().await;
}
