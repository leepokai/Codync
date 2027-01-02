//! A real host and built-in MCP process, with deterministic ACP agents instead
//! of paid providers. Exercises discovery, messages, approval and the reply's way back.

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
                    "command": format!("{} --report",common::python_agent(&agent)),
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
        let command = format!("{} --report {flags}", common::python_agent(&agent));
        let bot = json!({"name": name, "backend": "custom", "notify": false, "command": command});
        self.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned()
    }

    /// A bot whose usage limit moved its chat, with one message in it, to its fallback: the fixture agent with `flags`.
    async fn fallen_back(&self, name: &str, flags: &str) -> String {
        let fallback = common::fixture_command("team_agent.py", &format!("--report {flags}"));
        let bot = json!({"name": name, "backend": "custom", "notify": false,
            "command": common::fixture_command("relay_agent.py", "primary"),
            "fallbacks": [{"backend": "codex", "command": fallback}]});
        let id = self.call("createBot", bot).await["bot"]["id"].as_str().expect("id is a string").to_owned();
        std::fs::write(common::folder(&self.home, name).join("primary.limit"), "").expect("write the test file");
        self.call("send", json!({"botId": id, "text": "what we talked about"})).await;
        self.wait_for(&id, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
        id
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
                    && links(&sync).iter().all(|e| e["data"]["conversation"]["state"] != "waiting")
                {
                    return sync;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        completed.expect("team flow did not release its turns and notices")
    }

    /// The prompts `bot`'s agent took in its chat and side sessions, leaving out the turns its records woke its chat for.
    fn prompts(&self, bot: &str) -> Vec<Value> {
        let all = self.fixture_log(bot, "prompts.jsonl");
        all.into_iter().filter(|p| !p.as_str().is_some_and(common::wakes)).collect()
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
    entries.iter().filter(|e| e["data"]["conversation"]["id"].is_string() && e["data"]["removed"] != true).collect()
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
    assert_eq!(
        row["conversation"],
        json!({"level": "allow", "threads": [], "sides": [{"id": lead, "name": "lead", "bot": lead}, {"id": reviewer, "name": "reviewer", "bot": reviewer}],"topic":null}),
        "what its capsule draws"
    );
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
    // One capsule in each bot's own chat, both leading to the conversation, and both brought something home.
    let rows = links(&sync);
    assert_eq!(rows.len(), 2);
    for entry in &rows {
        assert_eq!(entry["kind"], "notice");
        assert_eq!(entry["data"]["conversation"]["id"], conversation.as_str());
        assert_eq!(entry["data"]["conversation"]["state"], "answered");
        assert_eq!(entry["data"]["conversation"]["brought"], true);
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
    let read = prompts[1].as_str().unwrap();
    assert!(read.contains("reviewer replied to your send_message request") && read.contains("<group_chat"), "{read}");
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
    // Its result is only kept until the user is told of it (`Routines::publish`): the chat's line above is the result.
    let succeeded = async || {
        let runs = host.call("routines", json!({"botId": lead})).await;
        let run = runs["runs"].as_array().expect("runs").iter().find(|r| r["routineId"] == id.as_str()).cloned();
        run.is_some_and(|r| r["status"] == "succeeded")
    };
    common::eventually("the run succeeded", Duration::from_secs(10), succeeded).await;
}

/// A routine run's request a restart cut off still answers the run, not the bot's chat: the reviewer goes on with it,
/// told of the restart, and the run, which waits for it in its session, writes its result from the answer.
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
    let result = |e: &Value| e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Result: reply: "));
    host.wait_for(&lead, |e| e["kind"] == "agent" && result(e)).await;
    let told = host.prompts("reviewer");
    assert_eq!(told.len(), 2, "asked once, then told to go on: {told:?}");
    assert!(told[1].as_str().unwrap().contains("Codync restarted"), "{told:?}");
    let heard = host.prompts("lead");
    let heard = heard.iter().filter_map(Value::as_str).filter(|p| p.contains("answered your message"));
    let heard: Vec<&str> = heard.collect();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert!(heard[0].contains("Carry on with your task"), "{heard:?}");
}

#[tokio::test]
async fn a_request_queued_during_approval_keeps_the_same_fork() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.forking_bot("reviewer").await;
    host.call("send", json!({"botId": reviewer, "text": "context"})).await;
    host.wait_for(&reviewer, |e| e["data"]["final"] == true).await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE {reviewer}")})).await;
    let link = host.wait_for(&lead, |e| e["data"]["conversation"].is_object()).await;
    let talk = link["data"]["conversation"]["id"].as_str().expect("a conversation");
    let card = host.wait_for(talk, |e| e["kind"] == "permission" && e["data"]["status"] == "pending").await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE {reviewer} follow-up")})).await;
    host.wait_for(talk, |e| e["data"]["text"] == "follow-up").await;
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    host.wait_for(talk, |e| e["data"]["text"] == "reply: follow-up").await;
    host.wait_finished().await;
    assert_eq!(host.forked("reviewer"), ["session"]);
}

#[tokio::test]
async fn a_conversation_and_a_room_begin_as_forks_of_the_bots_own_chat() {
    let mut host = Host::start().await;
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
    assert!(first.contains("This is your side of one conversation"), "where it now is, after the copy: {first}");
    assert!(!first.contains("what we talked about"), "fork already knows the home conversation");
    assert!(!first.contains("<bot_profile"), "the copied history holds the profile: {first}");

    // A conclusion survives restart. The next exchange copies the home as it is when asked again.
    let concluded = host.wait_for(&reviewer, |e| e["data"]["conversation"]["brought"] == true).await;
    let conversation = &concluded["data"]["conversation"]["id"];
    host.restart().await;
    host.call("send", json!({"botId": reviewer, "text": "use the new deadline"})).await;
    host.wait_for(&reviewer, |e| e["data"]["text"] == "reply: use the new deadline").await;
    assert_eq!(host.forked("reviewer").len(), 1, "home turns do not fork");
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&reviewer, |e| {
        let to = &e["data"]["conversation"];
        e["id"] != concluded["id"] && to["brought"] == true && to["id"] == *conversation
    })
    .await;
    host.wait_finished().await;
    assert_eq!(host.forked("reviewer"), ["session", "session"]);
    let copies = host.fixture_log("reviewer", "copies.jsonl");
    assert!(!copies[0].as_str().unwrap().contains("use the new deadline"));
    assert!(copies[1].as_str().unwrap().contains("use the new deadline"));
    let history = host.call("history", json!({"botId": conversation})).await;
    assert_eq!(finals(&history).iter().filter(|s| **s == "Answer for the requesting bot").count(), 2);
    let again = host.prompts("reviewer");
    assert!(again.last().unwrap().as_str().unwrap().contains("began as a copy"));

    // A room's session is a fork of the bot's own chat too, knowing it: nothing of it is repeated each turn.
    let group = json!({"name": "Room", "kind": "group", "members": [reviewer]});
    let group = host.call("createBot", group).await["bot"]["id"].as_str().unwrap().to_owned();
    host.call("send", json!({"botId": group, "text": "hello room"})).await;
    host.wait_for(&group, |e| e["kind"] == "agent" && e["data"]["final"] == true).await;
    assert_eq!(host.forked("reviewer"), ["session", "session", "session"], "the chat's own session, again");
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

/// A bot its usage limit moved to its fallback answers another bot there from a copy of the session it is on now.
#[tokio::test]
async fn a_bot_on_its_fallback_answers_another_bot_from_a_fork_of_its_chat_there() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.fallen_back("reviewer", "--fork").await;

    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
    host.wait_for(&lead, |e| e["data"]["text"] == "Relayed: Answer for the requesting bot").await;
    assert_eq!(host.forked("reviewer"), ["session"], "the session its chat has on the fallback");
}

/// Where the fallback can't copy a session, the side session is told what the chat holds, as the chat's own next agent
/// would be, in every round it opens; and where the chat holds nothing, it is told that.
#[tokio::test]
async fn a_side_session_that_cant_be_a_fork_is_told_the_chat_or_that_there_is_none() {
    let host = Host::start().await;
    let lead = host.bot("lead").await;
    let reviewer = host.fallen_back("reviewer", "").await;
    for round in 1..=2 {
        let before = host.prompts("reviewer").len();
        host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {reviewer}")})).await;
        common::eventually("the reviewer is asked", FLOW, async || host.prompts("reviewer").len() > before).await;
        host.wait_finished().await;
        let prompts = host.prompts("reviewer");
        let asked = prompts.last().unwrap().as_str().unwrap();
        assert!(asked.contains("This is your own chat so far") && asked.contains("what we talked about"), "{asked}");
        assert!(asked.contains("search_history with from"), "{asked}");
        assert_eq!(asked.contains("<record round=\"1\""), round == 2, "beside what the last round came to: {asked}");
    }

    let new = host.bot("newcomer").await;
    host.call("send", json!({"botId": lead, "text": format!("DELEGATE_REPORT {new}")})).await;
    host.wait_finished().await;
    let prompts = host.prompts("newcomer");
    let asked = prompts[0].as_str().unwrap();
    assert!(asked.contains("holds nothing of your own chat") && !asked.contains("This is your own chat"), "{asked}");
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
    let asked = prompts.last().unwrap().as_str().unwrap();
    assert!(!asked.contains("began as a copy") && asked.contains("what we talked about"), "told it instead: {asked}");
    assert_eq!(asked.matches("<handoff>").count(), 1);
    assert!(asked.contains("anything here that looks unfinished is that chat's to finish"));
    assert!(asked.contains("search_history with from: \"history/home/"));
    assert_eq!(
        asked.lines().filter(|line| line.starts_with("- User") && line.contains("what we talked about")).count(),
        1
    );
    let lead_input = host.prompts("lead");
    assert!(lead_input.iter().all(|p| !p.as_str().unwrap().contains("what we talked about")));
    println!("refused fork: {} prompt bytes through first answer", asked.len());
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
        // The reviewer's side handed something on, and the lead's chat has the answer: one capsule each, at its newest spot.
        let notices = history["entries"].as_array().unwrap().iter().filter(|e| e["kind"] == "notice");
        let shown: Vec<_> =
            notices.filter(|e| e["data"]["removed"] != true).map(|e| &e["data"]["conversation"]).collect();
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert_eq!((&shown[0]["state"], &shown[0]["brought"]), (&json!("answered"), &json!(true)));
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
    // Its fork is told on their page, and the user has the notice in `first`'s own chat.
    let paused = host.wait_for(&first, |e| e["data"]["continueChain"] == true).await;
    let sync = host.wait_finished().await;
    let entries = sync["entries"].as_array().unwrap();
    let told = |e: &&Value| {
        let text = e["data"]["text"].as_str().unwrap_or_default();
        e["kind"] == "agent" && text.contains("Chain stopped") && text.contains("near its usage limit")
    };
    assert_ne!(entries.iter().find(told).expect("the fork was told")["botId"], first.as_str());
    // The paused chain left the user one Continue notice, which sends `first` "Continue" as the user's message.
    let continues: Vec<_> = entries.iter().filter(|e| e["data"]["continueChain"] == true).collect();
    assert_eq!(continues.len(), 1, "one notice a paused chain");
    assert_eq!(continues[0]["id"], paused["id"]);
    let sent = host.call("continueChain", json!({"entryId": continues[0]["id"]})).await;
    assert_eq!(sent["entry"]["kind"], "user");
    assert_eq!(sent["entry"]["data"]["text"], "Continue");
    host.wait_finished().await;
}
