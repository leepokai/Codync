//! A real host and built-in MCP process, with deterministic ACP agents instead
//! of paid providers. Exercises discovery, messages, approval and the reply's way back.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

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

    async fn wait_for(&self, bot: &str, predicate: impl Fn(&Value) -> bool) -> Value {
        tokio::time::timeout(FLOW, async {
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
        .expect("team flow did not finish")
    }

    async fn wait_finished(&self) -> Value {
        let completed = tokio::time::timeout(FLOW, async {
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
        .await;
        completed.expect("team flow did not release its turns and notices")
    }

    /// The prompts `bot`'s agent took in its chat and side sessions, leaving out the conclusions handed home.
    fn prompts(&self, bot: &str) -> Vec<Value> {
        let all = self.fixture_log(bot, "prompts.jsonl");
        all.into_iter().filter(|p| !p.as_str().is_some_and(|p| p.starts_with("<conclusion"))).collect()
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

async fn team_event(
    events: &mut UnboundedReceiver<Value>,
    what: &str,
    mut matches: impl FnMut(&Value) -> bool,
) -> Value {
    tokio::time::timeout(FLOW, async {
        loop {
            let event = events.recv().await.unwrap_or_else(|| panic!("event stream closed before {what}"));
            assert_ne!(event["type"], "resync", "event stream fell behind before {what}");
            if matches(&event) {
                return event;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("event stream did not report {what}"))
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
    assert_eq!(row["conversation"], json!({"level": "allow", "threads": []}), "what its capsule draws");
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
    // One row in each bot's own chat, both leading to the conversation, and the reviewer's side concluded home.
    let rows = links(&sync);
    let entries = sync["entries"].as_array().unwrap();
    let settled: Vec<_> =
        entries.iter().filter(|e| e["data"]["conclusion"]["conversation"] == conversation.as_str()).collect();
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0]["botId"], reviewer.as_str());
    assert_eq!(rows.len(), 2);
    for entry in &rows {
        assert_eq!(entry["kind"], "notice");
        assert_eq!(entry["data"]["conversation"]["id"], conversation.as_str());
        assert_eq!(entry["data"]["conversation"]["status"], "completed");
    }
    let said = host.call("history", json!({"botId": conversation})).await;
    assert_eq!(finals(&said), ["PERMISSION review the changes", "reply: PERMISSION review the changes"]);
    let recipient_history = host.call("history", json!({"botId": reviewer})).await;
    assert_eq!(
        finals(&recipient_history),
        ["Noted"],
        "the answer is the lead's; the reviewer's chat reads the conclusion"
    );
    assert!(recipient_history["entries"].as_array().unwrap().iter().all(|e| e["kind"] != "user"));
    let lead_history = host.call("history", json!({"botId": lead})).await;
    assert_eq!(finals(&lead_history), ["Message queued", "Relayed: reply: PERMISSION review the changes"]);
    let prompts = host.prompts("lead");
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
    let queued = host.call("runRoutine", json!({"botId": lead, "id": id})).await;
    let run = queued["run"]["id"].as_str().expect("the run id");
    let reply = format!("routine-reply-{run}");
    // The scheduler clears the notification payload; the reply in the chat is the run's durable result.
    let result = host.wait_for(&lead, |e| e["id"] == reply && e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(result["data"]["text"], "Result: two findings", "the run's result is written from the answer");
    common::eventually("the run to succeed", FLOW, async || {
        let runs = host.call("routines", json!({"botId": lead})).await;
        runs["runs"].as_array().expect("runs").iter().any(|r| r["id"] == run && r["status"] == "succeeded")
    })
    .await;
    host.wait_finished().await;
    let lead_history = host.call("history", json!({"botId": lead})).await;
    assert_eq!(finals(&lead_history), ["Result: two findings"], "no reply turn in the lead's chat");
}

/// A routine run's request a restart cut off still answers the run, not the bot's chat: the request keeps which run
/// asked, and the run waits for it in its session.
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
async fn a_conversation_and_a_room_begin_as_forks_of_the_bots_own_chat() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.forking_bot("reviewer").await;
    host.call("send", json!({"botId": reviewer, "text": "what we talked about"})).await;
    host.wait_for(&reviewer, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;

    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&lead, |e| e["data"]["text"] == "Relayed: Answer for the requesting bot").await;
    host.wait_finished().await;
    assert_eq!(host.forked("reviewer"), ["session"], "the chat's own session");
    // Append-only: the fork's instructions, tools and agent settings are its source's to the byte (another prefix
    // reads none of the copied history from the prompt cache); only the id each server answers for is its own.
    let sessions = host.fixture_log("reviewer", "sessions.jsonl");
    let opened = |method: &str| sessions.iter().find(|r| r["method"] == method).expect(method)["params"].clone();
    let (source, fork) = (opened("session/new"), opened("session/fork"));
    assert_eq!(fork["_meta"], source["_meta"], "the fork's system prompt and agent settings");
    let servers = |params: &Value| {
        let mut servers = params["mcpServers"].clone();
        for server in servers.as_array_mut().unwrap() {
            let args = server["args"].as_array_mut().unwrap();
            if let Some(at) = args.iter().position(|a| a == "--bot") {
                args[at + 1] = json!("<bot>");
            }
        }
        servers
    };
    assert_eq!(servers(&fork), servers(&source), "the fork's tools");
    let prompts = host.prompts("reviewer");
    let first = prompts.last().unwrap().as_str().unwrap();
    assert!(first.contains("began as a copy of your own chat"), "{first}");
    assert!(first.contains("This is your chat in one group chat"), "where it now is, after the copy: {first}");
    assert!(!first.contains("<bot_profile"), "the copied history holds the profile: {first}");

    // The next request goes on in that session: nothing is forked or said again.
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    tokio::time::timeout(FLOW, async {
        while host.prompts("reviewer").len() <= prompts.len() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the second request");
    host.wait_finished().await;
    assert_eq!(host.forked("reviewer").len(), 1);
    let again = host.prompts("reviewer");
    assert!(!again.last().unwrap().as_str().unwrap().contains("began as a copy"));

    // A room's session is a fork of the bot's own chat too, knowing it: nothing of it is repeated each turn.
    let group = json!({"name": "Room", "kind": "group", "members": [reviewer]});
    let group = host.call("createBot", group).await["bot"]["id"].as_str().unwrap().to_owned();
    host.call("send", json!({"botId": group, "text": "hello room"})).await;
    host.wait_for(&group, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(host.forked("reviewer"), ["session", "session"], "the chat's own session, again");
    let room = host.prompts("reviewer");
    let room = room.last().unwrap().as_str().unwrap();
    assert!(room.contains("began as a copy of your own chat"), "{room}");
    assert!(!room.contains("what we talked about"), "the chat isn't pasted into the room's turn: {room}");
}

/// The bot's tools changed since its own chat's session opened (it became the lead, whose `chat` lists `open_plan`), and
/// that session keeps the ones it has while its cache may hold: a fork of it lists those too, each server answering for
/// the fork's own chat.
#[tokio::test]
async fn a_fork_opens_with_the_servers_its_source_opened_with() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.forking_bot("reviewer").await;
    host.call("setLead", json!({"botId": lead})).await;
    host.call("send", json!({"botId": reviewer, "text": "what we talked about"})).await;
    host.wait_for(&reviewer, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    host.call("setLead", json!({"botId": reviewer})).await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&lead, |e| e["data"]["text"] == "Relayed: Answer for the requesting bot").await;
    host.wait_finished().await;

    let sessions = host.fixture_log("reviewer", "sessions.jsonl");
    let chat = |method: &str| {
        let request = sessions.iter().find(|r| r["method"] == method).expect(method);
        let servers = request["params"]["mcpServers"].as_array().unwrap();
        let args = servers.iter().find(|s| s["name"] == "chat").expect("chat")["args"].as_array().unwrap();
        let at = args.iter().position(|a| a == "--bot").expect("whose it is");
        (args[at + 1].as_str().unwrap().to_owned(), args.iter().any(|a| a == "--lead"))
    };
    assert_eq!(chat("session/new"), (reviewer.clone(), false));
    let (whose, lead_tools) = chat("session/fork");
    assert!(!lead_tools, "the tools its source has");
    assert_ne!(whose, reviewer, "answering for its own chat, never its source's");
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
    let prompts = host.prompts("reviewer");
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
        let kinds: Vec<_> = notices
            .iter()
            .map(|n| {
                if n["data"]["conclusion"].is_object() {
                    "conclusion"
                } else {
                    n["data"]["conversation"]["status"].as_str().unwrap()
                }
            })
            .collect();
        // The reviewer's side answered, so its conclusion goes home to its chat.
        let expected = if bot == &reviewer { vec!["completed", "conclusion"] } else { vec!["completed"] };
        assert_eq!(kinds, expected);
        assert!(!history["entries"].as_array().unwrap().iter().any(|e| e["data"]["text"] == "Report for the user"));
        if bot == &reviewer {
            assert_eq!(finals(&history), ["Noted"]);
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
    assert_eq!(reports, ["Report for the user", "Second report for the user", "Noted"]);
    assert!(entries.iter().any(|e| {
        e["kind"] == "agent" && e["data"]["final"] != true && e["data"]["text"] == "Private completion trace"
    }));
    let prompts = host.prompts("reviewer");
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
    // How many replies `first` took: a sync's catch-up keeps only each bot's newest rows, so its links would level off.
    let log = common::folder(&host.home, "first").join("prompts.jsonl");
    let handoffs = || async { std::fs::read_to_string(&log).unwrap_or_default().lines().count() };
    common::eventually("the chain went on past 8 handoffs", FLOW, async || handoffs().await >= 12).await;
    // With the brake off (the default) `first`'s plan at 95% stops nothing; turned on, it pauses its next reply turn.
    common::claude_statusline(&host.base, &host.token, 95.0).await;
    let past = handoffs().await;
    common::eventually("the chain went on past 90% with the brake off", FLOW, async || handoffs().await >= past + 2)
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

#[tokio::test]
async fn completion_identifies_the_sent_reply_and_is_empty_for_the_adjacent_request() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let recipient = host.fixture_bot("Recipient", "team_agent.py", "").await;
    let sender = host.fixture_bot("Sender", "team_agent.py", "").await;

    let mut events = host.events().await;
    tokio::time::timeout(FLOW, async {
        let hello = events.recv().await.expect("the stream sends hello");
        assert_eq!(hello["type"], "hello");
        for _ in 0..hello["catchUp"].as_u64().expect("hello counts the catch-up events") {
            events.recv().await.expect("the stream sends the full catch-up");
        }
    })
    .await
    .expect("catch-up before sending any messages");

    host.call("send", json!({"botId": recipient, "text": "REPORT"})).await;
    let sent = team_event(&mut events, "the direct reply", |event| {
        let entry = &event["entry"];
        event["type"] == "entry"
            && entry["botId"] == recipient
            && entry["data"]["final"] == true
            && entry["data"]["text"] == "Second report for the user"
    })
    .await;
    let sent = &sent["entry"];
    let direct = team_event(&mut events, "the recipient's direct turn completing", |event| {
        event["type"] == "bot" && event["bot"]["id"] == recipient && event["bot"]["status"] == "idle"
    })
    .await;
    assert_eq!(direct["bot"]["completionReplyId"], sent["id"]);
    assert_eq!(direct["completionPublished"], true);
    assert_eq!(common::bot(&host.snapshot().await, &recipient)["completionReplyId"], sent["id"]);

    let check_room_completion = |event: &Value, conversation: Option<&str>| {
        let bot = &event["bot"];
        if event["type"] == "bot" && conversation.map_or_else(|| bot["conversation"].is_object(), |id| bot["id"] == id)
        {
            assert_eq!(bot.get("completionReplyId"), Some(&Value::Null), "live conversation update had a reply ID");
            assert_eq!(event["completionPublished"], false);
        }
    };
    let check_pending_completion = |event: &Value, conversation: Option<&str>| {
        check_room_completion(event, conversation);
        let bot = &event["bot"];
        if event["type"] == "bot" && bot["id"] == recipient {
            assert_eq!(event["completionPublished"], false, "the earlier reply isn't published again");
            assert_eq!(bot.get("completionReplyId"), Some(&sent["id"]), "live recipient update lost the direct reply");
        }
    };

    host.call("send", json!({"botId": sender, "text": format!("DELEGATE {recipient}")})).await;
    let active = team_event(&mut events, "the recipient working in the conversation", |event| {
        check_pending_completion(event, None);
        event["type"] == "bot" && event["bot"]["id"] == recipient && event["bot"]["groupChats"][0]["group"].is_string()
    })
    .await;
    let conversation = active["bot"]["groupChats"][0]["group"].as_str().unwrap();
    let permission = team_event(&mut events, "the conversation's approval card", |event| {
        check_pending_completion(event, Some(conversation));
        let entry = &event["entry"];
        event["type"] == "entry"
            && entry["botId"] == conversation
            && entry["kind"] == "permission"
            && entry["data"]["status"] == "pending"
    })
    .await;
    team_event(&mut events, "the conversation waiting on approval", |event| {
        check_pending_completion(event, Some(conversation));
        event["type"] == "bot" && event["bot"]["id"] == conversation && event["bot"]["status"] == "needsYou"
    })
    .await;
    let own_chat = host.call("getBot", json!({"botId": recipient})).await;
    assert_eq!(own_chat["bot"]["completionReplyId"], sent["id"]);
    let room = host.call("getBot", json!({"botId": conversation})).await;
    assert_eq!(room["bot"].get("completionReplyId"), Some(&Value::Null));

    let reacted = host.call("react", json!({"entryId": sent["id"], "emoji": "👍"})).await;
    assert_eq!(reacted["entry"]["id"], sent["id"]);
    // A reaction updates the old final reply; observe it before a new home reply can arrive.
    team_event(&mut events, "the reaction on the earlier reply", |event| {
        check_pending_completion(event, Some(conversation));
        event["type"] == "entry" && event["entry"]["id"] == sent["id"] && event["rev"] == reacted["entry"]["rev"]
    })
    .await;
    host.call("respondPermission", json!({"entryId": permission["entry"]["id"], "optionId": "allow"})).await;

    let mut conclusion_reply = None;
    let (mut room_idle, mut relayed, mut home_completed) = (false, false, false);
    team_event(&mut events, "the conversation, relay and home conclusion finishing", |event| {
        check_room_completion(event, Some(conversation));
        let entry = &event["entry"];
        if event["type"] == "entry"
            && entry["botId"] == recipient
            && entry["kind"] == "agent"
            && entry["data"]["final"] == true
        {
            assert_eq!(entry["data"]["text"], "Noted", "the side reply never becomes a home reply");
            conclusion_reply = Some(entry["id"].clone());
        }
        let bot = &event["bot"];
        if event["type"] == "bot" {
            if bot["id"] == recipient {
                let id = &bot["completionReplyId"];
                if event["completionPublished"] == true {
                    assert!(!home_completed, "a completion is published only once");
                    assert_eq!(Some(id), conclusion_reply.as_ref(), "only the home conclusion publishes a reply");
                    home_completed = true;
                } else {
                    assert!(
                        id.is_null() || id == &sent["id"] || Some(id) == conclusion_reply.as_ref(),
                        "a side reply can't replace the home reply: {event}"
                    );
                }
            }
            if bot["status"] == "idle" {
                room_idle |= bot["id"] == conversation;
                relayed |= bot["id"] == sender && bot["lastMessage"] == "Relayed: reply: PERMISSION review the changes";
            }
        }
        room_idle && relayed && home_completed
    })
    .await;

    let snapshot = host.snapshot().await;
    assert!(links(&snapshot).iter().all(|e| e["data"]["conversation"]["status"] == "completed"));
    let idle = common::bot(&snapshot, &recipient);
    assert_eq!(idle["status"], "idle");
    assert_eq!(idle["lastMessage"], "Noted");
    assert_eq!(idle["completionReplyId"], conclusion_reply.expect("the home conclusion reply"));
    let room = host.call("getBot", json!({"botId": conversation})).await;
    assert_eq!(room["bot"].get("completionReplyId"), Some(&Value::Null));
}

#[tokio::test]
async fn a_room_publishes_its_reply_for_the_room_and_not_the_member() {
    if common::python_missing() {
        return;
    }
    let host = common::host::Host::start().await;
    let member = host.fixture_bot("Member", "team_agent.py", "").await;
    let made =
        host.call("createBot", json!({"name": "Room", "kind": "group", "members": [member], "notify": false})).await;
    let group = made["bot"]["id"].as_str().unwrap();
    let mut events = host.events().await;
    host.call("send", json!({"botId": group, "text": "hello"})).await;
    let reply = team_event(&mut events, "the group reply", |event| {
        if event["type"] == "bot" {
            assert_eq!(event["completionPublished"], false);
        }
        let entry = &event["entry"];
        event["type"] == "entry"
            && entry["botId"] == group
            && entry["kind"] == "agent"
            && entry["data"]["final"] == true
    })
    .await;
    let publication =
        team_event(&mut events, "the group completion publication", |e| e["completionPublished"] == true).await;
    assert_eq!(publication["bot"]["id"], group);
    assert_eq!(publication["bot"]["completionReplyId"], reply["entry"]["id"]);
}

#[tokio::test]
async fn delegated_request_alerts_the_recipient_only_for_its_home_conclusion() {
    let host = common::host::Host::start().await;
    let recipient = host.fixture_bot("Recipient", "team_agent.py", "").await;
    let sender = host.fixture_bot("Sender", "team_agent.py", "").await;

    host.reply(&recipient, "hello first").await;
    common::eventually("the initial muted reply finished", FLOW, async || {
        common::bot(&host.snapshot().await, &recipient)["status"] == "idle"
    })
    .await;
    let earlier = host.call("history", json!({"botId": recipient})).await;
    assert_eq!(finals(&earlier), ["reply: hello first"]);

    let mut events = host.events().await;
    host.call("updateBot", json!({"id": recipient, "notify": true})).await;
    tokio::time::timeout(FLOW, async {
        loop {
            let event = events.recv().await.expect("the event stream closed before the notification setting changed");
            if event["type"] == "bot" && event["bot"]["id"] == recipient && event["bot"]["notify"] == true {
                break;
            }
        }
    })
    .await
    .expect("the event stream did not report that recipient notifications were enabled");

    host.call("send", json!({"botId": sender, "text": format!("DELEGATE_REPORT {recipient}")})).await;
    common::eventually("the sender relayed the delegated reply", FLOW, async || {
        let history = host.call("history", json!({"botId": sender})).await;
        finals(&history).iter().any(|text| text.starts_with("Relayed:"))
    })
    .await;
    let is_recipient_alert = |event: &Value| event["type"] == "alert" && event["alert"]["botId"] == recipient;
    let conclusion = team_event(&mut events, "the recipient's conclusion alert", is_recipient_alert).await;
    assert_eq!(conclusion["alert"]["kind"], "done", "{conclusion}");
    assert_eq!(conclusion["alert"]["body"], "Noted", "only the conclusion should alert the recipient");
    let recipient_history = host.call("history", json!({"botId": recipient})).await;
    assert_eq!(finals(&recipient_history), ["reply: hello first", "Noted"], "the side-session reply stays there");

    // A later normal turn on the same actor still alerts with its own reply.
    let quoted = earlier["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["data"]["text"] == "reply: hello first")
        .unwrap();
    // sleep-ok: the conclusion used this bot's Done alert slot for push::ALERT_GAP.
    tokio::time::sleep(Duration::from_secs(5)).await;
    host.call(
        "send",
        json!({"botId": recipient, "text": "notification control\n\nsecond paragraph", "replyTo": quoted["id"]}),
    )
    .await;
    let normal = team_event(&mut events, "the later normal reply alert", is_recipient_alert).await;
    assert_eq!(normal["alert"]["kind"], "done", "{normal}");
    let control = "reply: notification control\n\nsecond paragraph";
    assert_eq!(normal["alert"]["body"], control, "{normal}");
    let history = host.call("history", json!({"botId": recipient})).await;
    assert_eq!(finals(&history), ["reply: hello first", "Noted", control]);
}
