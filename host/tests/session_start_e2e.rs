//! A turn whose agent holds up the opening of its session (`switch_asking_agent.py`): what the agent asks before it
//! answers is a card, and Stop, a new session and a host restart don't wait for it (#1844).

use common::host::Host;
use common::steer::{entries, idle, status};
use common::{eventually, python_missing};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::net::TcpListener;
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(30);
/// The message whose turn the agent holds up, in words no prompt of Codync's has.
const HELD: &str = "count the walnuts";

/// A bot on model `big` whose conversation its agent has on `small`, as one that began before the bot's model was
/// changed. The next message opens it again and asks for `big`, which the agent holds up as the file `how` says.
async fn on_another_model(host: &mut Host, how: &str) -> String {
    let bot = host.fixture_bot("Ares", "switch_asking_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "model": "big"})).await;
    host.reply(&bot, "one").await;
    let folder = host.workspace(&bot);
    host.restart(|_| {
        let sessions = folder.join("sessions.json");
        let kept = std::fs::read_to_string(&sessions).expect("the agent kept its session");
        std::fs::write(&sessions, kept.replace("\"big\"", "\"small\"")).expect("put the session on the other model");
        std::fs::write(folder.join(how), "").expect("say how the agent holds the switch up");
    })
    .await;
    bot
}

async fn send(host: &Host, bot: &str, text: &str) -> String {
    let sent = host.call("send", json!({"botId": bot, "text": text})).await;
    sent["entry"]["id"].as_str().expect("send answers its entry").to_owned()
}

/// Sends `HELD` and waits until the agent holds up its switch to `big`: the message's id.
async fn held_up(host: &Host, bot: &str) -> String {
    let switches = host.requests(bot, "session/set_config_option").len();
    let held = send(host, bot, HELD).await;
    eventually("the agent was asked for the model", SOON, async || {
        host.requests(bot, "session/set_config_option").len() > switches
    })
    .await;
    held
}

/// The approval card the agent waits on.
async fn card(host: &Host, bot: &str) -> Value {
    let mut card = Value::Null;
    eventually("the agent's question is a card", SOON, async || {
        let entries = entries(host, bot).await;
        let waits = |e: &&Value| e["kind"] == "permission" && e["data"]["status"] == "pending";
        card = entries.iter().find(waits).cloned().unwrap_or_default();
        card.is_object()
    })
    .await;
    card
}

/// The bot's replies, once it is idle.
async fn replies(host: &Host, bot: &str) -> Vec<String> {
    eventually("the turn ended", SOON, async || idle(host, bot).await).await;
    let entries = entries(host, bot).await;
    let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    finals.map(|e| e["data"]["text"].as_str().expect("a reply has text").to_owned()).collect()
}

/// The `silent` agent answers from now on.
fn answers_again(host: &Host, bot: &str) {
    std::fs::remove_file(host.workspace(bot).join("silent")).expect("the agent held the switch up");
}

#[tokio::test]
async fn what_an_agent_asks_before_it_answers_is_a_card_and_the_turn_goes_on_with_the_answer() {
    if python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = on_another_model(&mut host, "asks").await;
    held_up(&host, &bot).await;
    let card = card(&host, &bot).await;
    assert_eq!(card["data"]["title"], "Large context switch: big");
    assert_eq!(common::bot(&host.snapshot().await, &bot)["status"], "needsYou");

    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow_once"})).await;
    eventually("the message was answered", SOON, async || replies(&host, &bot).await.len() == 2).await;
    assert_eq!(replies(&host, &bot).await, ["on big, 1 heard", "on big, 2 heard"], "in the conversation it had");
}

#[tokio::test]
async fn a_model_switch_the_user_turns_down_leaves_the_conversation_on_its_model() {
    if python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = on_another_model(&mut host, "asks").await;
    held_up(&host, &bot).await;
    let card = card(&host, &bot).await;
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": "deny"})).await;
    eventually("the message was answered", SOON, async || replies(&host, &bot).await.len() == 2).await;
    assert_eq!(replies(&host, &bot).await, ["on big, 1 heard", "on small, 2 heard"]);
    let said = entries(&host, &bot).await;
    assert!(
        said.iter().any(|e| e["kind"] == "notice" && e["data"]["text"].as_str().is_some_and(|t| t.contains("small"))),
        "{said:?}"
    );
}

#[tokio::test]
async fn stop_frees_a_bot_whose_agent_never_answers_and_the_conversation_goes_on() {
    if python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = on_another_model(&mut host, "silent").await;
    let held = held_up(&host, &bot).await;
    let three = send(&host, &bot, "three").await;
    let stopped = Instant::now();
    host.call("stop", json!({"botId": bot})).await;
    eventually("the bot is free", SOON, async || idle(&host, &bot).await).await;
    assert!(stopped.elapsed() < Duration::from_secs(8), "after {:?}", stopped.elapsed());
    assert_eq!(status(&host, &bot, &held).await, "sent");
    assert_eq!(status(&host, &bot, &three).await, "cancelled", "Stop takes what waited too");

    answers_again(&host, &bot);
    host.reply(&bot, "four").await;
    assert_eq!(replies(&host, &bot).await, ["on big, 1 heard", "on big, 2 heard"], "in the conversation it had");
}

#[tokio::test]
async fn a_new_session_frees_a_bot_whose_agent_never_answers() {
    if python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let bot = on_another_model(&mut host, "silent").await;
    held_up(&host, &bot).await;
    let began = Instant::now();
    host.call("newSession", json!({"botId": bot})).await;
    eventually("the bot is free", SOON, async || idle(&host, &bot).await).await;
    assert!(began.elapsed() < Duration::from_secs(8), "after {:?}", began.elapsed());

    answers_again(&host, &bot);
    host.reply(&bot, "three").await;
    assert_eq!(replies(&host, &bot).await, ["on big, 1 heard", "on big, 1 heard"], "a conversation of its own");
}

#[tokio::test]
async fn a_message_whose_session_never_opened_reaches_the_agent_after_a_restart() {
    if python_missing() {
        return;
    }
    // Its own probe: a test host's is the host itself, so one that stops reads itself offline, and would keep the
    // message for when the network is back.
    let network = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let probe = network.local_addr().expect("its address").to_string();
    let mut host = Host::start_with(&[("CODYNC_NET_PROBE", OsStr::new(&probe))]).await;
    let bot = on_another_model(&mut host, "silent").await;
    held_up(&host, &bot).await;
    let silent = host.workspace(&bot).join("silent");
    host.restart(|_| std::fs::remove_file(silent).expect("the agent held the switch up")).await;
    eventually("the message was answered", SOON, async || replies(&host, &bot).await.len() == 2).await;
    let heard =
        std::fs::read_to_string(host.workspace(&bot).join("sessions.json")).expect("the agent keeps its sessions");
    assert!(heard.contains(HELD), "the agent never got the message: {heard}");
}
