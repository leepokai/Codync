//! A turn whose agent says nothing (`silent_agent.py`), as one whose provider is down: a card in the chat says so and
//! offers the ways out, where such a turn held up its bot's chat for ever (#1793).

use common::host::Host;
use common::steer::{entries, entry, idle, status};
use common::{eventually, fixture_command, python_missing};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::time::{Duration, SystemTime};

const SOON: Duration = Duration::from_secs(40);
/// How long this host's agents may say nothing, in seconds.
const QUIET: &str = "1";
const WAIT: &str = "Keep waiting";
const RESTART: &str = "Restart Custom command";
const MOVE_ON: &str = "Go on with Custom command";

async fn start() -> Host {
    Host::start_with(&[("CODYNC_SILENT_TURN_SECS", OsStr::new(QUIET))]).await
}

/// A bot whose agent `name` has answered it once, with the agent `next` after it when there is one.
async fn bot(host: &Host, name: &str, next: Option<&str>) -> String {
    let agent = |name: &str| fixture_command("silent_agent.py", name);
    let fallbacks: Vec<Value> = next.iter().map(|n| json!({"backend": "custom", "command": agent(n)})).collect();
    let bot = json!({"name": name, "backend": "custom", "command": agent(name), "connectors": [], "notify": false,
        "fallbacks": fallbacks});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot returns an id").to_owned();
    host.reply(&bot, "one").await;
    bot
}

/// The agent `name` goes silent from its next prompt on, as the files `how` say; one started again answers.
fn goes_silent(host: &Host, bot: &str, name: &str, how: &[&str]) {
    for file in how.iter().chain(&["silent"]) {
        std::fs::write(host.workspace(bot).join(format!("{name}.{file}")), "").expect("say how it goes silent");
    }
}

/// Every process of the agent `name` is silent, one started later too.
fn stays_silent(host: &Host, bot: &str, name: &str) {
    goes_silent(host, bot, name, &[]);
    let file = std::fs::File::options().write(true).open(host.workspace(bot).join(format!("{name}.silent")));
    let later = SystemTime::now() + Duration::from_hours(1);
    file.expect("open the file just written").set_modified(later).expect("date it after any start");
}

/// The silent agent `name` answers after all.
fn speaks(host: &Host, bot: &str, name: &str) {
    std::fs::remove_file(host.workspace(bot).join(format!("{name}.silent"))).expect("it was silent");
}

async fn send(host: &Host, bot: &str, text: &str) {
    host.call("send", json!({"botId": bot, "text": text})).await;
}

/// The card that waits in the bot's chat.
async fn waiting_card(host: &Host, bot: &str) -> Option<Value> {
    entries(host, bot).await.into_iter().find(|e| e["data"]["decision"] == true && e["data"]["status"] == "pending")
}

async fn card(host: &Host, bot: &str) -> Value {
    let mut card = None;
    eventually("a card says the agent is silent", SOON, async || {
        card = waiting_card(host, bot).await;
        card.is_some()
    })
    .await;
    card.expect("waited for above")
}

async fn press(host: &Host, card: &Value, choice: &str) {
    host.call("respondDecision", json!({"entryId": card["id"], "option": choice})).await;
}

/// What the bot's agents answered, once it is idle.
async fn replies(host: &Host, bot: &str) -> Vec<String> {
    eventually("the turn ended", SOON, async || idle(host, bot).await).await;
    let entries = entries(host, bot).await;
    let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    finals.map(|e| e["data"]["text"].as_str().expect("a reply has text").to_owned()).collect()
}

/// What each process of agent `name` was asked, by the method's last word.
fn asked(host: &Host, bot: &str, name: &str) -> Vec<String> {
    let log = host.log(bot, &format!("{name}.jsonl"));
    let methods = log.iter().map(|r| r["method"].as_str().expect("a request names its method"));
    methods.map(|method| method.rsplit('/').next().expect("a method has a last word").to_owned()).collect()
}

/// The words of the last prompt agent `name` got.
fn last_prompt(host: &Host, bot: &str, name: &str) -> String {
    let log = host.log(bot, &format!("{name}.jsonl"));
    let prompt = log.iter().rfind(|r| r["method"] == "session/prompt").expect("it was prompted");
    prompt["params"]["prompt"][0]["text"].as_str().expect("a prompt starts with text").to_owned()
}

#[tokio::test]
async fn a_turn_whose_agent_went_silent_goes_on_with_the_next_one_and_so_do_the_messages_behind_it() {
    if python_missing() {
        return;
    }
    let host = start().await;
    let bot = bot(&host, "first", Some("second")).await;
    goes_silent(&host, &bot, "first", &["meter"]);
    send(&host, &bot, "count the walnuts").await;
    send(&host, &bot, "and the figs").await;

    let card = card(&host, &bot).await;
    assert_eq!(card["data"]["choices"], json!([WAIT, RESTART, MOVE_ON]));
    let question = card["data"]["question"].as_str().expect("the card asks");
    assert!(question.starts_with("Custom command has sent nothing for"), "{question}");
    assert_eq!(common::bot(&host.snapshot().await, &bot)["status"], "working", "it may still be at work");

    press(&host, &card, MOVE_ON).await;
    eventually("both messages were answered", SOON, async || replies(&host, &bot).await.len() == 3).await;
    assert_eq!(replies(&host, &bot).await, ["first answered", "second answered", "second answered"]);
    assert_eq!(entry(&host, &bot, card["id"].as_str().expect("an entry has an id")).await["data"]["selected"], MOVE_ON);
}

/// Its card is in its bot's chat, as every card of a thread.
#[tokio::test]
async fn a_thread_the_user_started_goes_on_with_the_next_agent_too() {
    if python_missing() {
        return;
    }
    let host = start().await;
    let bot = bot(&host, "first", Some("second")).await;
    stays_silent(&host, &bot, "first");
    let task = host.call("startThread", json!({"botId": bot, "text": "count the walnuts"})).await["taskId"].clone();

    let card = card(&host, &bot).await;
    assert_eq!(card["data"]["task"], task, "{card}");
    press(&host, &card, MOVE_ON).await;
    host.task(&bot, "the thread is done", |t| t["id"] == task && t["status"] == "done").await;
    let prompt = last_prompt(&host, &bot, "second");
    assert!(prompt.contains("count the walnuts") && prompt.contains("said nothing for a long time"), "{prompt}");
}

#[tokio::test]
async fn an_agent_started_again_takes_the_message_it_never_began() {
    if python_missing() {
        return;
    }
    let host = start().await;
    let bot = bot(&host, "only", None).await;
    goes_silent(&host, &bot, "only", &["deaf"]);
    send(&host, &bot, "count the walnuts").await;

    let card = card(&host, &bot).await;
    assert_eq!(card["data"]["choices"], json!([WAIT, RESTART]), "no other agent to go on with");
    press(&host, &card, RESTART).await;
    eventually("the message was answered", SOON, async || replies(&host, &bot).await.len() == 2).await;
    let twice = ["initialize", "new", "prompt", "prompt", "initialize", "load", "prompt"];
    assert_eq!(asked(&host, &bot, "only"), twice, "a new process, in the same session");
    assert!(last_prompt(&host, &bot, "only").contains("count the walnuts"));
}

#[tokio::test]
async fn an_agent_started_again_goes_on_from_where_it_fell_silent() {
    if python_missing() {
        return;
    }
    let host = start().await;
    let bot = bot(&host, "only", None).await;
    goes_silent(&host, &bot, "only", &["began"]);
    send(&host, &bot, "count the walnuts").await;

    press(&host, &card(&host, &bot).await, RESTART).await;
    eventually("the message was answered", SOON, async || replies(&host, &bot).await.len() == 2).await;
    let prompt = last_prompt(&host, &bot, "only");
    assert!(prompt.contains("continue exactly where you left off") && !prompt.contains("walnuts"), "{prompt}");
    let said = entries(&host, &bot).await;
    assert!(said.iter().any(|e| e["data"]["text"] == "Looking into it"), "what it had said stays: {said:?}");
}

/// The session may have gone with the process that hung: the agent refuses to load it, or no longer offers to.
#[tokio::test]
async fn an_agent_started_again_without_its_session_gets_the_message_with_what_it_had_done() {
    if python_missing() {
        return;
    }
    let host = start().await;
    for name in ["refuses", "forgets"] {
        let bot = bot(&host, name, None).await;
        goes_silent(&host, &bot, name, &["began", name]);
        send(&host, &bot, "count the walnuts").await;

        press(&host, &card(&host, &bot).await, RESTART).await;
        eventually("the message was answered", SOON, async || replies(&host, &bot).await.len() == 2).await;
        let prompt = last_prompt(&host, &bot, name);
        assert!(prompt.contains("count the walnuts") && prompt.contains("Looking into it"), "{name}: {prompt}");
        let asked = asked(&host, &bot, name);
        let times = |method: &str| asked.iter().filter(|asked| *asked == method).count();
        assert_eq!((times("new"), times("prompt")), (2, 3), "{name}: once more, in one new session: {asked:?}");
        let said = entries(&host, &bot).await;
        assert!(said.iter().all(|e| e["data"]["style"] != "error"), "{name}: nothing failed: {said:?}");
    }
}

#[tokio::test]
async fn a_message_that_joined_a_silent_turn_goes_out_once_when_the_agent_lost_its_session() {
    if python_missing() {
        return;
    }
    let host = start().await;
    let bot = bot(&host, "only", None).await;
    goes_silent(&host, &bot, "only", &["began", "refuses"]);
    send(&host, &bot, "count the walnuts").await;
    eventually("it began", SOON, async || {
        entries(&host, &bot).await.iter().any(|e| e["data"]["text"] == "Looking into it")
    })
    .await;
    let figs = host.call("send", json!({"botId": bot, "text": "and the figs"})).await["entry"]["id"].clone();
    host.call("steer", json!({"botId": bot, "entryId": figs})).await;
    let figs = figs.as_str().expect("an entry has an id");
    eventually("it joined the turn", SOON, async || status(&host, &bot, figs).await == "sent").await;

    press(&host, &card(&host, &bot).await, RESTART).await;
    eventually("both messages were answered", SOON, async || replies(&host, &bot).await.len() == 3).await;
    let prompts = host.log(&bot, "only.jsonl").into_iter().filter(|r| r["method"] == "session/prompt");
    let asked = prompts.filter(|r| r.to_string().contains("and the figs")).count();
    assert_eq!(asked, 1, "in one prompt of the new session");
}

#[tokio::test]
async fn waiting_on_brings_another_card_later_which_goes_once_the_agent_answers() {
    if python_missing() {
        return;
    }
    let host = start().await;
    let bot = bot(&host, "slow", None).await;
    goes_silent(&host, &bot, "slow", &[]);
    send(&host, &bot, "count the walnuts").await;

    let first = card(&host, &bot).await;
    press(&host, &first, WAIT).await;
    let second = card(&host, &bot).await;
    assert_ne!(first["id"], second["id"]);
    speaks(&host, &bot, "slow");
    eventually("the message was answered", SOON, async || replies(&host, &bot).await.len() == 2).await;
    assert!(waiting_card(&host, &bot).await.is_none(), "nothing is left to press");
    let left = entries(&host, &bot).await;
    assert!(left.iter().all(|e| e["id"] != second["id"]), "{left:?}");
    assert_eq!(asked(&host, &bot, "slow"), ["initialize", "new", "prompt", "prompt"], "it was left to its work");
}

#[tokio::test]
async fn an_agent_that_waits_for_the_user_or_for_its_tool_is_not_silent() {
    if python_missing() {
        return;
    }
    let host = start().await;
    let (asks, calls) = (bot(&host, "asks", None).await, bot(&host, "calls", None).await);
    let silent = bot(&host, "silent", None).await;
    goes_silent(&host, &asks, "asks", &["asks"]);
    goes_silent(&host, &calls, "calls", &["calls"]);
    send(&host, &asks, "count the walnuts").await;
    send(&host, &calls, "count the walnuts").await;
    eventually("its question is a card", SOON, async || {
        entries(&host, &asks).await.iter().any(|e| e["kind"] == "permission" && e["data"]["status"] == "pending")
    })
    .await;
    eventually("its call is in the chat", SOON, async || {
        entries(&host, &calls).await.iter().any(|e| e["kind"] == "tool")
    })
    .await;
    // Silent later than both, it is told of before either.
    goes_silent(&host, &silent, "silent", &[]);
    send(&host, &silent, "count the walnuts").await;
    let told = card(&host, &silent).await;
    assert!(waiting_card(&host, &calls).await.is_none(), "a call may take longer");
    card(&host, &calls).await;
    assert!(waiting_card(&host, &asks).await.is_none(), "it waits for the user");

    host.call("stop", json!({"botId": silent})).await;
    eventually("the bot is free", SOON, async || idle(&host, &silent).await).await;
    let left = entries(&host, &silent).await;
    assert!(left.iter().all(|e| e["id"] != told["id"]), "a stopped turn has no way out to offer: {left:?}");
}
