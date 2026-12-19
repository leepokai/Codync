//! A real host and its built-in `chat` MCP server, with a scripted agent: a bot asks the user to choose, the call
//! returns at once, the card stays open past the turn, and the user's press or typed answer comes back to the bot as
//! their next message, a turn of its own.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;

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
    async fn post(&self, method: &str, body: Value) -> reqwest::Response {
        reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .expect("the request reaches the server")
    }

    async fn card(&self, bot: &str) -> Value {
        self.wait_for(bot, "notice", |e| e["data"]["decision"] == true && e["data"]["status"] == "pending").await
    }

    async fn status(&self, bot: &str, status: &str) {
        common::eventually("bot status", Duration::from_secs(20), async || {
            common::snapshot(&self.base, &self.token).await["bots"]
                .as_array()
                .expect("bots is a list")
                .iter()
                .any(|b| b["id"] == bot && b["status"] == status)
        })
        .await;
    }

    fn prompts(&self) -> Vec<String> {
        std::fs::read_to_string(common::folder(&self.home, "Ada").join("prompts.jsonl"))
            .expect("read the file")
            .lines()
            .map(str::to_owned)
            .collect()
    }
    async fn start() -> Self {
        let home = std::env::temp_dir().join(format!("codync-decision-e2e-{}", uuid::Uuid::new_v4()));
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
            .timeout(Duration::from_mins(2))
            .send()
            .await
            .expect("the request reaches the server");
        let status = response.status();
        let value: Value = response.json().await.expect("the response is JSON");
        assert!(status.is_success(), "{method}: {value}");
        value
    }

    async fn bot(&self) -> String {
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        self.call(
            "createBot",
            json!({
                "name": "Ada", "backend": "custom", "notify": false,
                "command": common::python_agent(&agent),
            }),
        )
        .await["bot"]["id"]
            .as_str()
            .expect("id is a string")
            .to_owned()
    }

    async fn wait_for(&self, bot: &str, kind: &str, predicate: impl Fn(&Value) -> bool) -> Value {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let history = self.call("history", json!({"botId": bot})).await;
                if let Some(entry) = history["entries"]
                    .as_array()
                    .expect("entries is a list")
                    .iter()
                    .find(|e| e["kind"] == kind && predicate(e))
                {
                    return entry.clone();
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the decision card flow did not finish")
    }
}

/// Asks: the call returns at once and the turn ends with the card open; between turns the chat reads idle (clients
/// take needsYou for a running turn), the card still pending.
async fn open_card(host: &Host, bot: &str, ask: &str) -> Value {
    host.call("send", json!({"botId":bot,"text":ask})).await;
    let card = host.card(bot).await;
    let done = host.wait_for(bot, "agent", |e| e["data"]["final"] == true).await;
    let told = done["data"]["text"].as_str().expect("the reply is text");
    assert!(told.starts_with("Asked: ") && told.contains(r#""asked":true"#), "the call returned at once: {told}");
    host.status(bot, "idle").await;
    host.wait_for(bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "pending").await
}

#[tokio::test]
async fn a_choice_card_returns_at_once_and_the_press_becomes_the_users_next_message() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Ship now or wait?|Ship now|Wait for Friday|Wait for Friday").await;

    // The card: the question, the options in order, and the one the bot suggests.
    assert_eq!(card["data"]["question"], "Ship now or wait?", "{card}");
    assert_eq!(card["data"]["choices"], json!(["Ship now", "Wait for Friday"]));
    assert!(card["data"].get("options").is_none(), "legacy permission decoders retain their shape");
    assert_eq!(card["data"]["recommended"], 1);
    assert_eq!(card["data"]["author"], bot);
    assert!(card["data"]["text"].as_str().unwrap().starts_with("Ship now or wait?"));
    assert_eq!(host.prompts().len(), 1, "nothing waited in the call");

    // A press that names no option changes nothing; a real one is the user's next message, quoting the question.
    assert!(
        !host.post("respondDecision", json!({"entryId": card["id"], "option": "Later"})).await.status().is_success()
    );
    let answered = host.call("respondDecision", json!({"entryId": card["id"], "option": "Wait for Friday"})).await;
    assert_eq!(answered["choice"], "Wait for Friday");
    let said = host.wait_for(&bot, "user", |e| e["data"]["from"] == "decision").await;
    assert_eq!(said["data"]["text"], "Wait for Friday");
    assert_eq!(said["data"]["replyTo"]["text"], "Ship now or wait?");
    let card = host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "answered").await;
    assert_eq!(card["data"]["selected"], "Wait for Friday");

    // The same press again isn't another answer.
    assert!(
        !host.post("respondDecision", json!({"entryId": card["id"], "option": "Ship now"})).await.status().is_success()
    );
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2, "the choice is a turn of its own");
    assert!(prompts[1].contains("Wait for Friday") && prompts[1].contains("Ship now or wait?"), "{}", prompts[1]);
}

#[tokio::test]
async fn a_card_refused_in_a_room_says_why() {
    let host = Host::start().await;
    let member = host.bot().await;
    let group =
        host.call("createBot", json!({"name": "Room", "kind": "group", "members": [member]})).await["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    // The member's room turn runs while the user's message is queued behind it: its answer is the room's, not a card.
    host.call("send", json!({"botId": group, "text": "ROOM_DECISION"})).await;
    let reply = host.wait_for(&group, "agent", |e| e["data"]["final"] == true).await;
    assert!(reply["data"]["text"].as_str().is_some_and(|e| e.contains("own chat")), "{reply}");
    let history = host.call("history", json!({"botId": member})).await;
    assert!(history["entries"].as_array().unwrap().iter().all(|e| e["data"]["decision"] != true));
}

#[tokio::test]
async fn numeric_button_labels_and_simultaneous_answers_are_delivered_once() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Number?|2|4|4").await;
    let body = json!({"entryId":card["id"],"option":"2"});
    let (one, two) = tokio::join!(host.post("respondDecision", body.clone()), host.post("respondDecision", body));
    assert_ne!(one.status().is_success(), two.status().is_success());
    let winner = if one.status().is_success() { one } else { two };
    assert_eq!(winner.json::<Value>().await.unwrap()["choice"], "2");
    host.wait_for(&bot, "user", |e| e["data"]["from"] == "decision").await;
    host.status(&bot, "idle").await;
    let history = host.call("history", json!({"botId":bot})).await;
    assert_eq!(history["entries"].as_array().unwrap().iter().filter(|e| e["data"]["from"] == "decision").count(), 1);
    assert_eq!(host.prompts().len(), 2);
}

#[tokio::test]
async fn a_typed_number_selects_the_twelfth_option_and_reaches_the_bot_with_it() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let choices: Vec<_> = (1..=12).map(|n| format!("Choice {n}")).collect();
    let card = open_card(&host, &bot, &format!("ASK Choose?|{}|Choice 12", choices.join("|"))).await;
    assert_eq!(card["kind"], "notice", "old clients show this kind in their chat");
    assert!(card["data"]["text"].as_str().unwrap().contains("12. Choice 12"));
    host.call("send", json!({"botId":bot,"text":"12"})).await;
    let answered = host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "answered").await;
    assert_eq!(answered["data"]["selected"], "Choice 12");
    let message = host.wait_for(&bot, "user", |e| e["data"]["text"] == "12").await;
    assert_eq!(message["data"]["text"], "12", "keep the user's exact text");
    assert_eq!(
        (&message["data"]["decisionId"], &message["data"]["decisionChoice"]),
        (&card["id"], &json!("Choice 12"))
    );
    assert_eq!(message["data"]["replyTo"]["text"], "Choose?");
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(
        prompts[1].contains(r"<decision_answer>\nSelected:\nChoice 12\n</decision_answer>")
            && prompts[1].contains("Choose?"),
        "{}",
        prompts[1]
    );
}

#[tokio::test]
async fn a_press_while_the_asking_turn_still_works_waits_behind_it() {
    let host = Host::start().await;
    let bot = host.bot().await;
    host.call("send", json!({"botId":bot,"text":"ASK_HOLD Which?|Left|Right"})).await;
    let card = host.card(&bot).await;
    host.call("respondDecision", json!({"entryId":card["id"],"option":"Right"})).await;
    host.status(&bot, "working").await;
    assert_eq!(host.prompts().len(), 1, "the asking turn goes on");
    std::fs::write(common::folder(&host.home, "Ada").join("release"), "continue").unwrap();
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2, "then the choice is a turn of its own");
    assert!(prompts[1].contains("Right"), "{}", prompts[1]);
}

#[tokio::test]
async fn stopping_expires_the_open_card_and_refuses_a_late_click() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Which?|Left|Right").await;
    host.call("stop", json!({"botId":bot})).await;
    host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "expired").await;
    host.status(&bot, "idle").await;
    assert!(!host.post("respondDecision", json!({"entryId":card["id"],"option":"Left"})).await.status().is_success());
    let history = host.call("history", json!({"botId":bot})).await;
    assert!(history["entries"].as_array().unwrap().iter().all(|e| e["data"]["from"] != "decision"));
}

#[tokio::test]
async fn the_users_own_words_answer_the_open_card() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Which?|Left|Right").await;
    host.call("send", json!({"botId":bot,"text":"Neither, go up"})).await;
    let answered = host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "answered").await;
    assert_eq!(answered["data"]["selected"], "Neither, go up");
    let said = host.wait_for(&bot, "user", |e| e["data"]["text"] == "Neither, go up").await;
    assert_eq!(said["data"]["decisionId"], card["id"]);
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("Neither, go up") && prompts[1].contains("Which?"), "{}", prompts[1]);
}

#[tokio::test]
async fn a_quoted_message_answers_the_open_card_and_keeps_its_quote() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Which?|Left|Right").await;
    let asked = host.wait_for(&bot, "user", |e| e["data"]["text"] == "ASK Which?|Left|Right").await;
    host.call("send", json!({"botId":bot,"text":"Left","replyTo":asked["id"]})).await;
    let answered = host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "answered").await;
    assert_eq!(answered["data"]["selected"], "Left");
    let said = host.wait_for(&bot, "user", |e| e["data"]["decisionId"] == card["id"]).await;
    assert_eq!(said["data"]["replyTo"]["id"], asked["id"], "the user's own quote stays");
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("Answers your card:") && prompts[1].contains("Which?"), "{}", prompts[1]);
    assert!(!host.post("respondDecision", json!({"entryId":card["id"],"option":"Left"})).await.status().is_success());
}

#[tokio::test]
async fn a_message_with_only_files_answers_the_open_card_with_their_names() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Which?|Left|Right").await;
    let upload = "11111111-2222-4333-8444-555555555555";
    let chunk = json!({"botId":bot,"uploadId":upload,"name":"plan.txt","offset":0,"data":"aGk=","done":true});
    host.call("upload", chunk).await;
    host.call("send", json!({"botId":bot,"text":"","attachments":[upload]})).await;
    let answered = host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "answered").await;
    assert_eq!(answered["data"]["selected"], "plan.txt");
    host.status(&bot, "idle").await;
}

#[tokio::test]
async fn a_slash_command_expires_the_open_card_and_runs_as_its_own_message() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Which?|Left|Right").await;
    host.call("send", json!({"botId":bot,"text":"/x something"})).await;
    host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "expired").await;
    host.status(&bot, "idle").await;
    assert_eq!(host.prompts().len(), 2, "{:?}", host.prompts());
    assert!(host.prompts()[1].contains("/x something"));
}

/// No call waits on `request_decision`'s card, so a host restart leaves it open (docs/plans/host-handoff-state.md): the
/// next host's actor takes it back, and a press is the bot's next message. `crash`: the host is killed (SIGKILL).
async fn restart_keeps_the_open_card(crash: bool) {
    let mut host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Which?|Left|Right").await;
    host.status(&bot, "idle").await;
    if crash {
        common::kill(&host.child.id().to_string());
        let _ = host.child.wait();
    } else {
        common::stop(&mut host.child);
    }
    let (child, base) = common::serve(&host.home).await;
    host.child = child;
    host.base = base;
    host.status(&bot, "idle").await;
    let history = host.call("history", json!({"botId": bot})).await;
    let kept = history["entries"]
        .as_array()
        .expect("entries is a list")
        .iter()
        .find(|e| e["id"] == card["id"])
        .expect("the card is still there")
        .clone();
    assert_eq!(kept["data"]["status"], "pending", "{kept}");
    host.call("respondDecision", json!({"entryId":card["id"],"option":"Left"})).await;
    host.wait_for(&bot, "user", |e| e["data"]["from"] == "decision" && e["data"]["text"] == "Left").await;
    host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "answered").await;
}

#[tokio::test]
async fn host_restart_keeps_the_open_card() {
    restart_keeps_the_open_card(false).await;
}

#[tokio::test]
async fn host_crash_keeps_the_open_card() {
    restart_keeps_the_open_card(true).await;
}

#[tokio::test]
async fn a_choice_after_send_message_keeps_that_message_and_the_card() {
    let host = Host::start().await;
    let bot = host.bot().await;
    host.call("send", json!({"botId":bot,"text":"ASK_AFTER_MESSAGE Which?|Left|Right"})).await;
    let card = host.card(&bot).await;
    // The message it sent is the turn's reply; the card stays open past the turn.
    host.wait_for(&bot, "agent", |e| e["data"]["text"] == "Here are your choices" && e["data"]["final"] == true).await;
    host.status(&bot, "idle").await;
    host.call("respondDecision", json!({"entryId":card["id"],"option":"Right"})).await;
    host.wait_for(&bot, "user", |e| e["data"]["from"] == "decision").await;
    host.status(&bot, "idle").await;
    assert_eq!(host.prompts().len(), 2);
}

#[tokio::test]
async fn a_turn_asks_one_question_and_parallel_calls_publish_only_one_card() {
    let host = Host::start().await;
    let bot = host.bot().await;
    host.call(
        "send",
        json!({"botId":bot,"text":r#"CHAT_TWICE request_decision {"question":"Which?","options":["Left","Right"]}"#}),
    )
    .await;
    common::eventually("the second parallel call was refused", Duration::from_secs(20), async || {
        common::folder(&host.home, "Ada").join("second-decision-refused").exists()
    })
    .await;
    let done = host.wait_for(&bot, "agent", |e| e["data"]["final"] == true).await;
    assert!(done["data"]["text"].as_str().unwrap().contains("one question at a time"), "{done}");
    let history = host.call("history", json!({"botId":bot})).await;
    assert_eq!(history["entries"].as_array().unwrap().iter().filter(|e| e["data"]["decision"] == true).count(), 1);
}

#[tokio::test]
async fn a_second_card_in_the_same_turn_is_refused_and_the_first_stays_open() {
    let host = Host::start().await;
    let bot = host.bot().await;
    host.call("send", json!({"botId":bot,"text":"ASK_TWICE Which?|Left|Right"})).await;
    let done = host.wait_for(&bot, "agent", |e| e["data"]["final"] == true).await;
    assert!(done["data"]["text"].as_str().unwrap().starts_with("Refused: "), "{done}");
    let first = host.card(&bot).await;
    assert_eq!(first["data"]["question"], "Which?");
}

#[tokio::test]
async fn answering_a_choice_keeps_an_unanswered_permission_in_needs_input() {
    let host = Host::start().await;
    let bot = host.bot().await;
    host.call("send", json!({"botId":bot,"text":"ASK_PERMISSION Which?|Left|Right"})).await;
    let card = host.card(&bot).await;
    let permission = host.wait_for(&bot, "permission", |e| e["data"]["status"] == "pending").await;
    host.call("respondDecision", json!({"entryId":card["id"],"option":"Right"})).await;
    host.status(&bot, "needsYou").await;
    host.call("respondPermission", json!({"entryId":permission["id"],"optionId":"allow"})).await;
    host.status(&bot, "idle").await;
    assert_eq!(host.prompts().len(), 2, "the choice is the next turn");
}

/// The alert kinds a message's turn sent, the bot's lead status set first for `open_plan`.
async fn alerts_of(ask: &str) -> Vec<String> {
    alerts_on(&common::host::Host::start().await, ask).await.1
}

/// [`alerts_of`] on `host`, with the bot's row as the turn ended.
async fn alerts_on(host: &common::host::Host, ask: &str) -> (Value, Vec<String>) {
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
    let new = json!({"name": "Ada", "backend": "custom", "command": common::python_agent(&agent)});
    let bot = host.call("createBot", new).await["bot"]["id"].as_str().expect("id is a string").to_owned();
    host.call("setLead", json!({"botId": bot})).await;
    let mut events = host.events().await;
    host.call("send", json!({"botId": bot, "text": ask})).await;
    let mut kinds = Vec::new();
    let mut replied = false;
    loop {
        // Once the reply is final, a second without news ends the turn's alerts.
        let wait = Duration::from_secs(if replied { 1 } else { 20 });
        let Ok(Some(event)) = tokio::time::timeout(wait, events.recv()).await else { break };
        replied |= event["entry"]["data"]["final"] == true;
        if event["type"] == "alert" {
            kinds.push(event["alert"]["kind"].as_str().expect("an alert names its kind").to_owned());
        }
    }
    assert!(replied, "the turn never replied to {ask}");
    (common::bot(&host.snapshot().await, &bot).clone(), kinds)
}

#[tokio::test]
async fn an_open_plan_card_alerts_that_it_needs_the_user_where_plan_mode_runs() {
    // Plan mode needs the OS sandbox: a host with it on, its home outside the temporary folders.
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("home-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).expect("create the test home");
    let host =
        common::host::Host::start_with(&[("CODYNC_SANDBOX", std::ffi::OsStr::new("on")), ("HOME", home.as_os_str())])
            .await;
    let (bot, kinds) = alerts_on(&host, r#"CHAT open_plan {"title": "Ship", "brief": "Plan the release"}"#).await;
    if !bot["planUnavailable"].is_null() {
        eprintln!("skipped: no plan mode on this computer: {}", bot["planUnavailable"]);
        return;
    }
    assert_eq!(kinds, ["needsInput"], "the card asking to open the plan waits on the user");
}

#[tokio::test]
async fn a_turn_that_left_a_card_open_alerts_only_that_it_needs_the_user() {
    assert_eq!(alerts_of("ASK Ship now or wait?|Ship now|Wait").await, ["needsInput"]);
    // The test host runs no OS sandbox: `open_plan` is refused before any card asks the user.
    let open_plan = r#"CHAT open_plan {"title": "Ship", "brief": "Plan the release"}"#;
    assert_eq!(alerts_of(open_plan).await, ["done"], "no card asks to open a plan that can't open");
    // A login card sends no alert of its own, so the turn that raised it says the user is needed.
    let login = r#"CONNECTORS request_login {"site": "example.com", "reason": "To read the board"}"#;
    assert_eq!(alerts_of(login).await, ["needsInput"]);
    assert_eq!(alerts_of("REPORT").await, ["done"], "a turn that asks nothing still says it is done");
}
