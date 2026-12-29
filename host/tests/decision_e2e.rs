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
        self.logged("prompts.jsonl")
    }

    /// The lines the agent logged to `file` in its folder; none before its first.
    fn logged(&self, file: &str) -> Vec<String> {
        let log = std::fs::read_to_string(common::folder(&self.home, "Ada").join(file)).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    /// Lets the turn that holds (`ASK_HOLD`) end.
    fn release(&self) {
        std::fs::write(common::folder(&self.home, "Ada").join("release"), "continue").expect("write the file");
    }

    async fn start() -> Self {
        let home = std::env::temp_dir().join(format!("codync-decision-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).expect("create the test folder");
        let (child, base) = common::serve(&home).await;
        let mut host = Self { child, home, base, token: String::new() };
        std::fs::read_to_string(host.home.join("token")).expect("read the file").trim().clone_into(&mut host.token);
        host
    }

    /// Another host on the same home. `crash`: this one is killed (SIGKILL).
    async fn restart(&mut self, crash: bool) {
        if crash {
            common::kill(&self.child.id().to_string());
            let _ = self.child.wait();
        } else {
            common::stop(&mut self.child);
        }
        (self.child, self.base) = common::serve(&self.home).await;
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
        self.bot_with("").await
    }

    /// A bot whose agent is started with `flags` (`--steer`: it takes a message into its running turn).
    async fn bot_with(&self, flags: &str) -> String {
        self.call(
            "createBot",
            json!({
                "name": "Ada", "backend": "custom", "notify": false,
                "command": common::fixture_command("team_agent.py", flags),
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
async fn a_members_card_waits_in_its_group_and_the_choice_goes_on_there() {
    let host = Host::start().await;
    let member = host.bot().await;
    let group =
        host.call("createBot", json!({"name": "Room", "kind": "group", "members": [member]})).await["bot"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let card = open_card(&host, &group, "ASK Which way?|Left|Right").await;
    assert_eq!(card["data"]["author"], member.as_str(), "{card}");
    host.call("respondDecision", json!({"entryId": card["id"], "option": "Left"})).await;
    common::eventually("the choice starts its next turn", Duration::from_secs(20), async || host.prompts().len() == 2)
        .await;
    assert!(host.prompts()[1].contains("Left"), "{:?}", host.prompts());
    host.status(&group, "idle").await;
    let history = host.call("history", json!({"botId": member})).await;
    let copied = history["entries"].as_array().unwrap().iter().any(|e| e["data"]["decision"] == true);
    assert!(!copied, "the user reads the group: its card needs no copy");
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

/// Asks in a turn that goes on until [`Host::release`]: its card, pending while that turn runs.
async fn ask_and_hold(host: &Host, bot: &str) -> Value {
    host.call("send", json!({"botId":bot,"text":"ASK_HOLD Which?|Left|Right"})).await;
    host.card(bot).await
}

/// `card` once it is answered and says whether its answer still waits for the running turn (`waits`).
async fn answered(host: &Host, bot: &str, card: &Value, waits: bool) -> Value {
    let says = |e: &Value| e["data"]["status"] == "answered" && e["data"]["answerWaits"].is_string() == waits;
    host.wait_for(bot, "notice", |e| e["id"] == card["id"] && says(e)).await
}

/// How the user answers a card with "Right".
#[derive(Clone, Copy)]
enum Answer {
    Press,
    /// These words in the message box: the option, or its number.
    Type(&'static str),
}

impl Answer {
    /// Answers `card`: the message that carries it, as saved.
    async fn right(self, host: &Host, bot: &str, card: &Value) -> Value {
        match self {
            Self::Press => host.call("respondDecision", json!({"entryId":card["id"],"option":"Right"})).await,
            Self::Type(words) => host.call("send", json!({"botId":bot,"text":words})).await,
        };
        host.wait_for(bot, "user", |e| e["data"]["decisionId"] == card["id"]).await
    }
}

/// The agent hears the answer in the turn that asked, at its next step: that turn may go on for hours.
async fn an_answer_joins_the_asking_turn(answer: Answer) {
    let host = Host::start().await;
    let bot = host.bot_with("--steer").await;
    let card = ask_and_hold(&host, &bot).await;
    let said = answer.right(&host, &bot, &card).await;
    let said = host.wait_for(&bot, "user", |e| e["id"] == said["id"] && e["data"]["status"] == "sent").await;
    assert_eq!(said["turn"], card["turn"], "the running turn's: {said}");
    answered(&host, &bot, &card, false).await;
    let steered = host.logged("steered.jsonl");
    assert_eq!(steered.len(), 1, "handed over once: {steered:?}");
    assert!(steered[0].contains("Right") && steered[0].contains("Which?"), "{steered:?}");

    host.release();
    host.wait_for(&bot, "agent", |e| {
        e["data"]["final"] == true && e["data"]["text"].as_str().is_some_and(|text| text.contains("Heard: "))
    })
    .await;
    host.status(&bot, "idle").await;
    assert_eq!(host.prompts().len(), 1, "no turn of its own");
    assert!(host.logged("cancels.jsonl").is_empty(), "never stopped for it");
}

#[tokio::test]
async fn a_press_joins_the_asking_turn_of_an_agent_that_takes_messages_mid_turn() {
    an_answer_joins_the_asking_turn(Answer::Press).await;
}

#[tokio::test]
async fn a_typed_answer_joins_the_asking_turn_of_an_agent_that_takes_messages_mid_turn() {
    an_answer_joins_the_asking_turn(Answer::Type("Right")).await;
}

/// An agent that can't take the answer mid-turn (started with `flags`) is never stopped for it: the card says the
/// answer waits, and it is the next turn.
async fn an_answer_waits_behind_the_asking_turn(answer: Answer, flags: &str) {
    let host = Host::start().await;
    let bot = host.bot_with(flags).await;
    let card = ask_and_hold(&host, &bot).await;
    let said = answer.right(&host, &bot, &card).await;
    answered(&host, &bot, &card, true).await;
    host.status(&bot, "working").await;
    assert_eq!(host.prompts().len(), 1, "the asking turn goes on");

    host.release();
    let said = host.wait_for(&bot, "user", |e| e["id"] == said["id"] && e["data"]["status"] == "sent").await;
    assert!(said["turn"].as_i64() > card["turn"].as_i64(), "a turn of its own: {said}");
    answered(&host, &bot, &card, false).await;
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2, "then the choice is a turn of its own");
    assert!(prompts[1].contains("Right") && prompts[1].contains("Which?"), "{}", prompts[1]);
    assert!(host.logged("cancels.jsonl").is_empty(), "never stopped for it");
}

#[tokio::test]
async fn a_press_while_the_asking_turn_still_works_waits_behind_it() {
    an_answer_waits_behind_the_asking_turn(Answer::Press, "").await;
}

#[tokio::test]
async fn a_typed_answer_while_the_asking_turn_still_works_waits_behind_it() {
    an_answer_waits_behind_the_asking_turn(Answer::Type("Right"), "").await;
}

#[tokio::test]
async fn a_press_the_agent_refuses_mid_turn_waits_behind_the_asking_turn() {
    an_answer_waits_behind_the_asking_turn(Answer::Press, "--steer=refuse").await;
}

#[tokio::test]
async fn a_press_the_agent_leaves_for_its_next_turn_waits_behind_the_asking_turn() {
    an_answer_waits_behind_the_asking_turn(Answer::Press, "--steer=next").await;
}

/// *Send now* on the card of an answer that waits: the turn of an agent that takes nothing mid-turn stops for it.
#[tokio::test]
async fn send_now_on_an_answered_card_hands_over_the_answer_that_waits() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = ask_and_hold(&host, &bot).await;
    Answer::Press.right(&host, &bot, &card).await;
    answered(&host, &bot, &card, true).await;
    host.call("steer", json!({"botId":bot,"entryId":card["id"]})).await;
    answered(&host, &bot, &card, false).await;
    host.status(&bot, "idle").await;
    assert_eq!(host.logged("cancels.jsonl").len(), 1, "the turn stopped for it");
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("Right"), "{}", prompts[1]);
    // Heard: there is nothing left to hand over.
    let again = host.post("steer", json!({"botId":bot,"entryId":card["id"]})).await;
    assert!(!again.status().is_success());
}

/// A card never says it is answered when the agent doesn't hear the answer: taken back while it waits, the card asks
/// again. An app from before the card said so still shows the answer as a queued message, with *Edit* and *Remove*.
#[tokio::test]
async fn taking_back_an_answer_that_waits_asks_again_on_its_card() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = ask_and_hold(&host, &bot).await;
    let pending = async || {
        let asks = |e: &Value| e["data"]["status"] == "pending" && e["data"]["selected"].is_null();
        let open = host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && asks(e)).await;
        assert_eq!(open["data"]["text"], card["data"]["text"], "as it was asked");
        assert!(open["data"]["answerWaits"].is_null(), "{open}");
        host.status(&bot, "needsYou").await;
    };
    // Removed.
    let pressed = Answer::Press.right(&host, &bot, &card).await;
    answered(&host, &bot, &card, true).await;
    host.call("unqueue", json!({"botId":bot,"entryId":pressed["id"]})).await;
    pending().await;
    // Edited: typed, it comes back to the message box.
    host.call("send", json!({"botId":bot,"text":"Neither"})).await;
    let typed = host.wait_for(&bot, "user", |e| e["data"]["decisionId"] == card["id"]).await;
    answered(&host, &bot, &card, true).await;
    let back = host.call("recallQueued", json!({"botId":bot,"entryId":typed["id"]})).await;
    assert_eq!(back["text"], "Neither");
    pending().await;

    // The answer given last is the one the agent hears.
    host.call("respondDecision", json!({"entryId":card["id"],"option":"Left"})).await;
    answered(&host, &bot, &card, true).await;
    host.release();
    answered(&host, &bot, &card, false).await;
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(prompts[1].contains("Left") && !prompts[1].contains("Right") && !prompts[1].contains("Neither"));
}

#[tokio::test]
async fn stopping_drops_an_answer_that_waits_and_its_card_expires() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let card = ask_and_hold(&host, &bot).await;
    Answer::Press.right(&host, &bot, &card).await;
    answered(&host, &bot, &card, true).await;
    host.call("stop", json!({"botId":bot})).await;
    let left = host.wait_for(&bot, "notice", |e| e["id"] == card["id"] && e["data"]["status"] == "expired").await;
    assert!(left["data"]["answerWaits"].is_null(), "{left}");
    host.status(&bot, "idle").await;
    assert_eq!(host.prompts().len(), 1, "the agent never hears it");
}

/// An answer that waits outlives the host: the next one hands it over, and its card stops saying it waits.
async fn restart_keeps_an_answer_that_waits(answer: Answer, crash: bool) {
    let mut host = Host::start().await;
    let bot = host.bot().await;
    let card = ask_and_hold(&host, &bot).await;
    answer.right(&host, &bot, &card).await;
    answered(&host, &bot, &card, true).await;
    host.restart(crash).await;
    host.release();
    answered(&host, &bot, &card, false).await;
    host.status(&bot, "idle").await;
    let prompts = host.prompts();
    let hears = |p: &&String| p.contains("Which?") && p.contains("Right") && !p.contains("ASK_HOLD");
    assert_eq!(prompts.iter().filter(hears).count(), 1, "{prompts:?}");
}

#[tokio::test]
async fn host_restart_keeps_an_answer_that_waits() {
    restart_keeps_an_answer_that_waits(Answer::Press, false).await;
}

#[tokio::test]
async fn host_crash_keeps_an_answer_that_waits() {
    restart_keeps_an_answer_that_waits(Answer::Press, true).await;
}

/// The agent still hears which option the number names, though the card it answers is closed by then.
#[tokio::test]
async fn host_restart_keeps_the_option_of_a_typed_number_that_waits() {
    restart_keeps_an_answer_that_waits(Answer::Type("2"), false).await;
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

/// No call waits on `request_decision`'s card, so a host restart leaves it open
/// (docs/architecture/agent-shim/stored-actions.md): the next host's actor takes it back, and a
/// press is the bot's next message. `crash`: the host is killed (SIGKILL).
async fn restart_keeps_the_open_card(crash: bool) {
    let mut host = Host::start().await;
    let bot = host.bot().await;
    let card = open_card(&host, &bot, "ASK Which?|Left|Right").await;
    host.status(&bot, "idle").await;
    host.restart(crash).await;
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

#[tokio::test]
async fn a_workflow_can_post_a_decision_in_the_bots_own_chat() {
    let host = Host::start().await;
    let bot = host.bot().await;
    let script = r#"export const meta = {name:"Choice"}
return await agent("Choose:\n\nASK Which?|Left|Right\n\nEnd", {bot:"BOT",required:true});"#
        .replace("BOT", &bot);
    let made = host.call("createWorkflow", json!({"title":"Choice","script":script})).await;
    host.call("startWorkflowRun", json!({"id":made["workflow"]["id"],"requestId":"decision"})).await;
    let card = host.card(&bot).await;
    assert!(card["data"]["workflowStepId"].is_string());
    assert_eq!(card["data"]["question"], "Which?");
}
