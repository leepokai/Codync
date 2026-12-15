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

    /// The host stops and starts again over the same folder, as an update does.
    async fn restart(&mut self) {
        common::stop(&mut self.child);
        (self.child, self.base) = common::serve(&self.home).await;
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

    /// A bot whose agent can fork a session.
    async fn forking_bot(&self, name: &str) -> String {
        self.fixture_bot(name, "--fork").await
    }

    /// A bot on the fixture agent started with `flags`.
    async fn fixture_bot(&self, name: &str, flags: &str) -> String {
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        let command = format!("{} {flags}", common::python_agent(&agent));
        let bot = json!({"name": name, "backend": "custom", "notify": false, "command": command});
        self.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
    }

    /// The session each of `bot`'s `session/fork` requests copied, oldest first.
    fn forked(&self, bot: &str) -> Vec<String> {
        let sessions = self.fixture_log(bot, "sessions.jsonl").into_iter().filter(|r| r["method"] == "session/fork");
        sessions.map(|r| r["params"]["sessionId"].as_str().expect("a source").to_owned()).collect()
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
                if sync["bots"].as_array().expect("bots is a list").iter().all(|b| b["status"] == "idle")
                    && links(&sync).iter().all(|e| e["data"]["conversation"]["status"] == "completed")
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

/// The rows the bots' own chats hold for what they asked each other.
fn links(sync: &Value) -> Vec<&Value> {
    let entries = sync["entries"].as_array().expect("entries is a list");
    entries.iter().filter(|e| e["data"]["conversation"]["id"].is_string()).collect()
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
    // Managing the team or not, a request is answered in the two bots' conversation.
    host.call("updateBot", json!({"id": reviewer, "manageTeam": true})).await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE {reviewer}")})).await;
    // The lead didn't wait: its turn ended as soon as the request was queued.
    let queued = host.wait_for(&lead, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(queued["data"]["text"], "Message queued");
    let sync = common::snapshot(&host.base, &host.token).await;
    let conversation = links(&sync)[0]["data"]["conversation"]["id"].as_str().expect("id is a string").to_owned();
    let row = sync["bots"].as_array().unwrap().iter().find(|b| b["id"] == conversation).expect("the conversation");
    assert_eq!(
        (&row["name"], &row["kind"], &row["members"]),
        (&json!("lead ⇄ reviewer"), &json!("group"), &json!([lead, reviewer]))
    );
    assert_eq!(row["conversation"], json!({}));
    let permission =
        host.wait_for(&conversation, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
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
    // One row in each bot's own chat, both leading to the conversation.
    let rows = links(&sync);
    assert_eq!(rows.len(), 2);
    for entry in &rows {
        assert_eq!(entry["kind"], "notice");
        assert_eq!(entry["data"]["conversation"]["id"], conversation.as_str());
        assert_eq!(entry["data"]["conversation"]["status"], "completed");
    }
    let said = host.call("history", json!({"botId": conversation})).await;
    assert_eq!(finals(&said), ["PERMISSION review the changes", "reply: PERMISSION review the changes"]);
    let recipient_history = host.call("history", json!({"botId": reviewer})).await;
    assert_eq!(finals(&recipient_history), Vec::<&str>::new(), "the answer is the lead's, not the reviewer's chat's");
    assert!(recipient_history["entries"].as_array().unwrap().iter().all(|e| e["kind"] != "user"));
    let lead_history = host.call("history", json!({"botId": lead})).await;
    assert_eq!(finals(&lead_history), ["Message queued", "Relayed: reply: PERMISSION review the changes"]);
    let prompts = host.fixture_log("lead", "prompts.jsonl");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].as_str().unwrap().contains("reviewer replied to your message_bot request"));
}

/// A routine's run asks another bot: the answer comes back to the run's own thread, which waits for it, and the run's
/// result is written from it. The lead's chat takes no reply turn.
#[tokio::test]
async fn a_routines_run_gets_its_answer_and_writes_its_result_from_it() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.bot("reviewer").await;
    let routine = json!({"botId": lead, "name": "Ask reviewer", "instruction": format!("RUN_ASK {reviewer} ANSWER two findings"),
        "triggers": [{"type": "webhook"}], "timeoutSeconds": 60});
    let id = host.call("saveRoutine", routine).await["routine"]["id"].as_str().expect("an id").to_owned();
    host.call("runRoutine", json!({"botId": lead, "id": id})).await;
    let result = host.wait_for(&lead, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(result["data"]["text"], "Result: two findings", "the run's result is written from the answer");
    let lead_history = host.call("history", json!({"botId": lead})).await;
    assert_eq!(finals(&lead_history), ["Result: two findings"], "no reply turn in the lead's chat");
    let runs = host.call("routines", json!({"botId": lead})).await;
    let run =
        runs["runs"].as_array().expect("runs").iter().find(|r| r["routineId"] == id.as_str()).expect("the run").clone();
    assert_eq!((&run["status"], &run["result"]), (&json!("succeeded"), &json!("Result: two findings")), "{run}");
}

/// A routine run's request a restart cut off still answers the run, not the bot's chat: the request keeps which run
/// asked, and the run, ended by the restart, is reopened with it.
#[tokio::test]
async fn a_runs_request_cut_off_by_a_restart_answers_the_run() {
    let mut host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.bot("reviewer").await;
    let routine = json!({"botId": lead, "name": "Ask reviewer", "instruction": format!("RUN_ASK {reviewer} BLOCK hold"),
        "triggers": [{"type": "webhook"}], "timeoutSeconds": 60});
    let id = host.call("saveRoutine", routine).await["routine"]["id"].as_str().expect("an id").to_owned();
    host.call("runRoutine", json!({"botId": lead, "id": id})).await;
    let asked = || std::fs::read_to_string(common::folder(&host.home, "reviewer").join("prompts.jsonl"));
    tokio::time::timeout(FLOW, async {
        while !asked().is_ok_and(|p| p.contains("BLOCK hold")) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the reviewer took the request");
    host.restart().await;
    let cut = "couldn't finish your message_bot request";
    let prompts =
        || std::fs::read_to_string(common::folder(&host.home, "lead").join("prompts.jsonl")).unwrap_or_default();
    tokio::time::timeout(FLOW, async {
        while !prompts().lines().any(|p| p.contains(cut)) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the answer reached the lead");
    let heard: Vec<String> = prompts().lines().filter(|p| p.contains(cut)).map(str::to_owned).collect();
    assert!(heard.iter().all(|p| p.contains("not the user's words") && !p.contains("bot_replies")), "{heard:?}");
}

#[tokio::test]
async fn a_conversation_begins_as_a_fork_of_the_bots_own_chat_and_a_group_doesnt() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.forking_bot("reviewer").await;
    host.call("send", json!({"botId": reviewer, "text": "what we talked about"})).await;
    host.wait_for(&reviewer, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;

    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&lead, |e| e["data"]["text"] == "Relayed: Answer for the requesting bot").await;
    host.wait_finished().await;
    assert_eq!(host.forked("reviewer"), ["session"], "the chat's own session");
    let prompts = host.fixture_log("reviewer", "prompts.jsonl");
    let first = prompts.last().unwrap().as_str().unwrap();
    assert!(first.contains("began as a copy of your own chat"), "{first}");

    // The next request goes on in that session: nothing is forked or said again.
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    tokio::time::timeout(FLOW, async {
        while host.fixture_log("reviewer", "prompts.jsonl").len() <= prompts.len() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the second request");
    host.wait_finished().await;
    assert_eq!(host.forked("reviewer").len(), 1);
    let again = host.fixture_log("reviewer", "prompts.jsonl");
    assert!(!again.last().unwrap().as_str().unwrap().contains("began as a copy"));

    // A group's session starts new.
    let group = json!({"name": "Room", "kind": "group", "members": [reviewer]});
    let group = host.call("createBot", group).await["bot"]["id"].as_str().unwrap().to_owned();
    host.call("send", json!({"botId": group, "text": "hello room"})).await;
    host.wait_for(&group, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(host.forked("reviewer").len(), 1);
}

#[tokio::test]
async fn a_conversation_whose_fork_the_agent_refuses_starts_new() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.fixture_bot("reviewer", "--fork --fork-fails").await;
    host.call("send", json!({"botId": reviewer, "text": "what we talked about"})).await;
    host.wait_for(&reviewer, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;

    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&lead, |e| e["data"]["text"] == "Relayed: Answer for the requesting bot").await;
    host.wait_finished().await;
    let opened = host.fixture_log("reviewer", "sessions.jsonl");
    let opened: Vec<&str> = opened.iter().filter_map(|r| r["method"].as_str()).collect();
    assert_eq!(opened, ["session/new", "session/fork", "session/new"]);
    let prompts = host.fixture_log("reviewer", "prompts.jsonl");
    assert!(!prompts.last().unwrap().as_str().unwrap().contains("began as a copy"));
}

#[tokio::test]
async fn a_bot_request_answers_the_sender_and_never_the_user() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.bot("reviewer").await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&lead, |e| e["kind"] == "agent" && e["data"]["text"] == "Relayed: Answer for the requesting bot")
        .await;
    host.wait_finished().await;
    for bot in [&lead, &reviewer] {
        let history = host.call("history", json!({"botId": bot})).await;
        let notices: Vec<_> = history["entries"].as_array().unwrap().iter().filter(|e| e["kind"] == "notice").collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0]["data"]["conversation"]["status"], "completed");
        assert!(!history["entries"].as_array().unwrap().iter().any(|e| e["data"]["text"] == "Report for the user"));
        if bot == &reviewer {
            assert_eq!(finals(&history), Vec::<&str>::new());
        }
    }
}

#[tokio::test]
async fn a_user_turn_beside_a_request_reports_in_the_recipient_chat() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.bot("reviewer").await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE {reviewer}")})).await;
    let permission = tokio::time::timeout(FLOW, async {
        loop {
            let sync = common::snapshot(&host.base, &host.token).await;
            let entries = sync["entries"].as_array().unwrap();
            if let Some(card) = entries.iter().find(|e| e["kind"] == "permission" && e["data"]["status"] == "pending") {
                return card.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the conversation's approval card");
    host.call("send", json!({"botId": reviewer, "text": "REPORT"})).await;
    host.wait_for(&reviewer, |e| {
        e["kind"] == "agent" && e["data"]["final"] == true && e["data"]["text"] == "Second report for the user"
    })
    .await;
    host.call("respondPermission", json!({"entryId": permission["id"], "optionId": "allow"})).await;
    host.wait_for(&lead, |e| e["data"]["text"] == "Relayed: reply: PERMISSION review the changes").await;
    let sync = host.wait_finished().await;
    // The request's limits were its conversation's: the user's own turn in the chat reports as usual.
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
    assert!(prompts[0].as_str().unwrap().contains("sent you this request"));
    assert_eq!(prompts[1], "REPORT");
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
        links(&sync).len()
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
