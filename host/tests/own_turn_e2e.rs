//! Turns an agent begins by itself in a bot's own chat (#1329), through a real host and `fixtures/own_turn_agent.py`:
//! Claude Code after work it left in the background, or woken by another of the user's sessions; any agent on its way to
//! a goal of its own.

use common::host::Host;
use common::steer::{entries, idle};
use serde_json::{Value, json};
use std::time::Duration;

const WITHIN: Duration = Duration::from_secs(30);

/// The bot's messages in the chat.
async fn shown(host: &Host, bot: &str) -> Vec<String> {
    let entries = entries(host, bot).await;
    let shown = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    shown.map(|e| e["data"]["text"].as_str().expect("a message has text").to_owned()).collect()
}

/// Has the agent begin a turn that says `said` (`own_turn_agent.py`), written whole before the agent can read it.
fn wake(host: &Host, bot: &str, said: &str) {
    let folder = host.workspace(bot);
    std::fs::write(folder.join("waking"), said).expect("write what the turn says");
    std::fs::rename(folder.join("waking"), folder.join("wake")).expect("wake the agent");
}

async fn idle_after_prompt(host: &Host, bot: &str, text: &str) {
    host.reply(bot, text).await;
    common::eventually("the bot is idle", WITHIN, async || idle(host, bot).await).await;
}

#[tokio::test]
async fn a_turn_the_agent_begins_by_itself_shows_in_the_bots_chat() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Claude", "own_turn_agent.py", "").await;
    idle_after_prompt(&host, &bot, "run it in the background").await;
    let asks = &host.log(&bot, "calls.jsonl")[0]["asks"];
    assert_eq!(asks["codync"], json!({"ownTurns": true}), "a chat asks for its agent's own turns: {asks}");
    assert!(asks["jetbrains"].is_null(), "not for a prompt to go on with them, as a thread does: {asks}");

    wake(&host, &bot, "The tests passed.");
    common::eventually("the agent's own turn shows", WITHIN, async || shown(&host, &bot).await.len() == 2).await;
    assert_eq!(shown(&host, &bot).await, ["Started.", "The tests passed."]);
    let turns: Vec<Value> = entries(&host, &bot).await.iter().map(|e| e["turn"].clone()).collect();
    assert_ne!(turns.first(), turns.last(), "it is a turn of its own");
    common::eventually("the bot is idle again", WITHIN, async || idle(&host, &bot).await).await;
}

#[tokio::test]
async fn an_own_turn_with_nothing_to_say_shows_nothing() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Claude", "own_turn_agent.py", "").await;
    idle_after_prompt(&host, &bot, "run it in the background").await;
    wake(&host, &bot, "pass");
    // Its `(pass)` is in the trace once the turn is there; the next message's turn comes after it.
    common::eventually("the pass is in the trace", WITHIN, async || {
        entries(&host, &bot).await.iter().any(|e| e["data"]["text"] == "(pass)")
    })
    .await;
    idle_after_prompt(&host, &bot, "and again").await;
    assert_eq!(shown(&host, &bot).await, ["Started.", "Started."]);
}

#[tokio::test]
async fn stop_ends_a_turn_the_agent_began_by_itself() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Claude", "own_turn_agent.py", "").await;
    idle_after_prompt(&host, &bot, "run it in the background").await;
    wake(&host, &bot, "slow");
    common::eventually("its own turn runs", WITHIN, async || {
        common::bot(&host.snapshot().await, &bot)["status"] == "working"
    })
    .await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the turn ended", WITHIN, async || idle(&host, &bot).await).await;
    let calls = host.log(&bot, "calls.jsonl");
    assert!(calls.iter().any(|c| c["cancel"] == "s1"), "the agent was told to stop: {calls:?}");
    idle_after_prompt(&host, &bot, "still there?").await;
}

/// A bot whose agent is in the middle of what it says in a turn it began by itself, until `release` is in its folder.
async fn halfway_in_its_own_turn(host: &Host, tells: &str) -> String {
    let bot = host.fixture_bot("Claude", "own_turn_agent.py", tells).await;
    idle_after_prompt(host, &bot, "run it in the background").await;
    wake(host, &bot, "half");
    common::eventually("it says the first half", WITHIN, async || {
        entries(host, &bot).await.iter().any(|e| e["data"]["text"] == "The tests ")
    })
    .await;
    bot
}

/// The host stops, or crashes, in the middle of it: the agent works on, and what it says next goes on in the same message
/// on the next host.
#[cfg(unix)]
#[tokio::test]
async fn a_turn_the_agent_began_by_itself_goes_on_across_a_host_restart_or_crash() {
    for (tells, crash) in [("", false), ("", true), ("qwen", false), ("opencode", false)] {
        let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", std::ffi::OsStr::new("on"))]).await;
        let bot = halfway_in_its_own_turn(&host, tells).await;
        if crash {
            host.crash();
        }
        host.restart(|_| {}).await;
        assert_eq!(common::bot(&host.snapshot().await, &bot)["status"], "working", "{tells} {crash}");
        std::fs::write(host.workspace(&bot).join("release"), "").expect("let the agent say the rest");
        common::eventually("its own turn ends", WITHIN, async || idle(&host, &bot).await).await;
        assert_eq!(shown(&host, &bot).await, ["Started.", "The tests passed."], "{tells} {crash}");
        assert_eq!(host.prompts(&bot).len(), 1, "{tells} {crash}: the agent was asked nothing again");
    }
}

/// An agent without a shim stops with the host, and so does one that doesn't tell when such a turn ends: the turn is
/// resumed in its session.
#[tokio::test]
async fn a_turn_the_agent_began_by_itself_is_resumed_where_the_agent_stops_with_the_host() {
    for (tells, shims) in [("", "off"), ("kilo", "on")] {
        let mut host = Host::start_with(&[("CODYNC_AGENT_SHIMS", std::ffi::OsStr::new(shims))]).await;
        let bot = halfway_in_its_own_turn(&host, tells).await;
        host.restart(|_| {}).await;
        common::eventually("the resumed turn ends", WITHIN, async || {
            host.prompts(&bot).len() == 2 && idle(&host, &bot).await
        })
        .await;
        let resumed = &host.prompts(&bot)[1];
        assert!(resumed.contains("<codync_note kind=\"restart\">"), "{tells}: {resumed}");
        assert_eq!(shown(&host, &bot).await.last().map(String::as_str), Some("Started."), "{tells}: it answered");
    }
}

/// Each way an agent tells of its own turns (`own_turn_agent.py`).
const TELLS: [&str; 4] = ["", "qwen", "opencode", "kilo"];

/// How many turns the agent began by itself.
fn begun(host: &Host, bot: &str) -> usize {
    host.log(bot, "calls.jsonl").iter().filter(|call| call["began"].is_string()).count()
}

#[tokio::test]
async fn turns_the_agent_goes_on_with_one_after_another_are_one_turn() {
    for tells in TELLS {
        let host = Host::start().await;
        let bot = host.fixture_bot("Goal", "own_turn_agent.py", tells).await;
        idle_after_prompt(&host, &bot, "go").await;
        wake(&host, &bot, "goal 3");
        common::eventually("its steps are one reply", WITHIN, async || shown(&host, &bot).await.len() == 2).await;
        // Kilo says nothing of its rounds, and these follow each other without the pause its own have.
        let apart = if tells == "kilo" { "" } else { "\n\n" };
        assert_eq!(shown(&host, &bot).await[1], ["step 1", "step 2", "step 3"].join(apart), "{tells}");
        common::eventually("the bot is idle again", WITHIN, async || idle(&host, &bot).await).await;
    }
}

/// Asks for `behind` (`own_turn_agent.py`), which the agent begins as soon as it has answered: the host reads it with the
/// answer. The chat's messages once the last of them ends with `last`.
async fn shown_with(host: &Host, bot: &str, behind: &str, last: &str) -> Vec<String> {
    let text = format!("in one write: {behind}");
    host.call("send", json!({"botId": bot, "text": text, "clientNonce": "n-1"})).await;
    common::eventually("all of it shows", WITHIN, async || {
        shown(host, bot).await.last().is_some_and(|said| said.ends_with(last))
    })
    .await;
    shown(host, bot).await
}

/// Two pieces of background work that ended in the meantime get a reply each.
#[tokio::test]
async fn what_the_agent_reports_right_behind_its_answer_is_no_part_of_it() {
    for tells in ["", "qwen"] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Claude", "own_turn_agent.py", tells).await;
        let shown = shown_with(&host, &bot, "The build passed. | The tests passed.", "The tests passed.").await;
        assert_eq!(shown, ["Started.", "The build passed.", "The tests passed."], "{tells}");
    }
}

#[tokio::test]
async fn a_goal_the_agent_goes_on_with_right_behind_its_answer_is_no_part_of_it() {
    for tells in ["", "qwen", "opencode"] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Goal", "own_turn_agent.py", tells).await;
        let shown = shown_with(&host, &bot, "goal 2", "step 2").await;
        assert_eq!(shown, ["Started.", "step 1\n\nstep 2"], "{tells}");
    }
}

/// The steps the chat holds of what the agent goes on with, as it numbers them.
async fn steps(host: &Host, bot: &str) -> Vec<usize> {
    let entries = entries(host, bot).await;
    let said = entries.iter().filter(|e| e["kind"] == "agent").filter_map(|e| e["data"]["text"].as_str());
    said.flat_map(|text| text.split("step ")).filter_map(|n| n.split_whitespace().next()?.parse().ok()).collect()
}

/// The agent begins a round as it ends the last, so no moment without one ever comes. `DeepSeek` Harness tells of neither.
#[tokio::test]
async fn a_message_goes_out_between_two_rounds_and_no_round_is_lost() {
    for tells in ["", "qwen", "dsh"] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Goal", "own_turn_agent.py", tells).await;
        host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n-1"})).await;
        common::eventually("it replies", WITHIN, async || shown(&host, &bot).await == ["Started."]).await;
        wake(&host, &bot, "goal");
        common::eventually("it goes on by itself", WITHIN, async || begun(&host, &bot) > 1).await;
        host.call("send", json!({"botId": bot, "text": "and now?", "clientNonce": "n-2"})).await;
        common::eventually("the agent has the message", WITHIN, async || host.prompts(&bot).len() == 2).await;
        let then = begun(&host, &bot);
        common::eventually("it goes on after it", WITHIN, async || begun(&host, &bot) > then + 2).await;
        host.call("stop", json!({"botId": bot})).await;
        common::eventually("the turn ended", WITHIN, async || idle(&host, &bot).await).await;
        let steps = steps(&host, &bot).await;
        assert!(steps.len() > then, "{tells}: {steps:?}");
        assert_eq!(steps, (1..=steps.len()).collect::<Vec<_>>(), "{tells}");
        // Nothing tells where the answer of `DeepSeek` Harness ends, should its next round say something at once.
        let ends = if tells == "dsh" { str::contains } else { str::ends_with };
        let shown = shown(&host, &bot).await;
        assert!(ends(&shown[2], "Started."), "{tells}: what it goes on with is no part of its answer: {shown:?}");
    }
}

#[tokio::test]
async fn stop_ends_the_turns_the_agent_goes_on_with() {
    for tells in TELLS {
        let host = Host::start().await;
        let bot = host.fixture_bot("Goal", "own_turn_agent.py", tells).await;
        idle_after_prompt(&host, &bot, "go").await;
        wake(&host, &bot, "goal");
        common::eventually("it goes on by itself", WITHIN, async || begun(&host, &bot) > 3).await;
        assert_eq!(common::bot(&host.snapshot().await, &bot)["status"], "working", "{tells}");
        host.call("stop", json!({"botId": bot})).await;
        common::eventually("the turn ended", WITHIN, async || idle(&host, &bot).await).await;
        let stopped = begun(&host, &bot);
        idle_after_prompt(&host, &bot, "still there?").await;
        assert_eq!(begun(&host, &bot), stopped, "{tells}: it began none after the stop");
    }
}

#[tokio::test]
async fn a_message_sent_while_the_agent_says_something_by_itself_waits_for_its_end() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Goal", "own_turn_agent.py", "kilo").await;
    idle_after_prompt(&host, &bot, "go").await;
    wake(&host, &bot, "talk");
    common::eventually("its own turn runs", WITHIN, async || {
        common::bot(&host.snapshot().await, &bot)["status"] == "working"
    })
    .await;
    host.call("send", json!({"botId": bot, "text": "and now?", "clientNonce": "n-2"})).await;
    common::eventually("the message is answered", WITHIN, async || {
        shown(&host, &bot).await.len() > 2 && idle(&host, &bot).await
    })
    .await;
    let said: Vec<String> = (1..=8).map(|word| format!("word {word} ")).collect();
    assert_eq!(shown(&host, &bot).await, ["Started.", &said.concat(), "Started."]);
}

/// `DeepSeek` Harness thinks for as long as it takes before its next round says a word: it works by then already, and
/// Stop reaches it there.
#[tokio::test]
async fn an_agent_that_goes_on_with_a_goal_works_before_it_says_a_word() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Goal", "own_turn_agent.py", "dsh").await;
    // The reply is read first: the prompt's turn is over by then, so what works after it is the goal's.
    let turns = async || {
        shown(&host, &bot).await == ["Started."] && common::bot(&host.snapshot().await, &bot)["status"] == "working"
    };
    host.call("send", json!({"botId": bot, "text": "go on until it is done", "clientNonce": "n-1"})).await;
    common::eventually("it works on after its reply", WITHIN, turns).await;
    let cancels = || host.log(&bot, "calls.jsonl").iter().filter(|call| call["cancel"] == "s1").count();
    assert_eq!(cancels(), 0);
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the turn ended", WITHIN, async || idle(&host, &bot).await).await;
    assert_eq!(cancels(), 1, "the agent was told to stop");
    assert!(host.log(&bot, "calls.jsonl").iter().any(|call| call["close"] == "s1"), "a cancel can miss a round");
}

/// How often the agent was told `what` (`cancel`, `close`).
fn told(host: &Host, bot: &str, what: &str) -> usize {
    host.log(bot, "calls.jsonl").iter().filter(|call| call[what] == "s1").count()
}

/// The prompt is answered and the agent hasn't begun its next round, so nothing runs that a Stop could end.
#[tokio::test]
async fn a_stop_between_two_rounds_ends_the_next_as_it_begins() {
    for tells in ["", "qwen", "opencode"] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Goal", "own_turn_agent.py", tells).await;
        idle_after_prompt(&host, &bot, "go").await;
        host.call("stop", json!({"botId": bot})).await;
        assert_eq!(
            told(&host, &bot, "cancel"),
            0,
            "{tells}: nothing runs, and Codex would take it for the next message's"
        );

        wake(&host, &bot, "goal");
        let by = if tells == "opencode" { "close" } else { "cancel" };
        common::eventually("the round is stopped", WITHIN, async || told(&host, &bot, by) > 0).await;
        common::eventually("the turn ended", WITHIN, async || idle(&host, &bot).await).await;
        let stopped = begun(&host, &bot);
        idle_after_prompt(&host, &bot, "still there?").await;
        assert_eq!(shown(&host, &bot).await, ["Started.", "Started."], "{tells}: it says nothing after the stop");
        assert_eq!(begun(&host, &bot), stopped, "{tells}: it goes on no more");
        let notices = entries(&host, &bot).await.iter().filter(|e| e["data"]["text"] == "Stopped.").count();
        assert_eq!(notices, 1, "{tells}: one Stop, one line");
    }
}

/// Kilo waits for seconds between two rounds and tells of neither: its next one never begins.
#[tokio::test]
async fn a_stop_while_kilo_waits_for_its_next_round_ends_its_goal() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Goal", "own_turn_agent.py", "kilo").await;
    idle_after_prompt(&host, &bot, "go").await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the agent was told", WITHIN, async || told(&host, &bot, "cancel") == 1).await;
    wake(&host, &bot, "goal");
    common::eventually("its next round is due", WITHIN, async || {
        host.log(&bot, "calls.jsonl").iter().any(|call| call["woke"] == "goal")
    })
    .await;
    idle_after_prompt(&host, &bot, "still there?").await;
    assert_eq!(begun(&host, &bot), 0, "it began none after the stop");
}

/// `DeepSeek` Harness is at work on its next round as the reply shows, whether or not the host has begun it by then.
#[tokio::test]
async fn a_stop_right_behind_a_reply_ends_the_goal_it_goes_on_with() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Goal", "own_turn_agent.py", "dsh").await;
    host.call("send", json!({"botId": bot, "text": "go on until it is done", "clientNonce": "n-1"})).await;
    common::eventually("it replies", WITHIN, async || shown(&host, &bot).await == ["Started."]).await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("its session closes", WITHIN, async || told(&host, &bot, "close") == 1).await;
    common::eventually("the bot is idle", WITHIN, async || idle(&host, &bot).await).await;
    assert_eq!(told(&host, &bot, "cancel"), 1);
    idle_after_prompt(&host, &bot, "still there?").await;
    assert_eq!(shown(&host, &bot).await, ["Started.", "Started."]);
}

/// What the agent says about work it left in the background is news the user still wants, also after a Stop.
#[tokio::test]
async fn a_report_on_background_work_shows_after_a_stop() {
    for tells in ["", "qwen"] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Claude", "own_turn_agent.py", tells).await;
        idle_after_prompt(&host, &bot, "run it in the background").await;
        host.call("stop", json!({"botId": bot})).await;
        wake(&host, &bot, "The tests passed.");
        common::eventually("the report shows", WITHIN, async || shown(&host, &bot).await.len() == 2).await;
        assert_eq!(shown(&host, &bot).await, ["Started.", "The tests passed."], "{tells}");
        assert_eq!(told(&host, &bot, "cancel"), 0, "{tells}");
    }
}

#[tokio::test]
async fn stopping_between_deepseek_rounds_leaves_the_goal_stopped_and_the_chat_reusable() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Goal", "own_turn_agent.py", "dsh").await;
    host.call("send", json!({"botId": bot, "text": "go", "clientNonce": "n-1"})).await;
    wake(&host, &bot, "goal");
    common::eventually("it goes on by itself", WITHIN, async || begun(&host, &bot) > 3).await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the turn ended", WITHIN, async || idle(&host, &bot).await).await;
    let stopped = begun(&host, &bot);
    assert!(host.log(&bot, "calls.jsonl").iter().any(|call| call["close"] == "s1"), "a cancel can miss a round");
    idle_after_prompt(&host, &bot, "still there?").await;
    assert!(host.log(&bot, "calls.jsonl").iter().any(|call| call["resume"] == "s1"), "the same session reopens");
    assert_eq!(begun(&host, &bot), stopped, "no new rounds after Stop");
}

/// Answers what the bot's agent asks for in its own turn, on its card.
async fn answer_its_card(host: &Host, bot: &str, option: &str) {
    let mut card = None;
    common::eventually("its card waits", WITHIN, async || {
        let entries = entries(host, bot).await;
        card = entries.into_iter().find(|e| e["kind"] == "permission" && e["data"]["status"] == "pending");
        card.is_some()
    })
    .await;
    let card = card.expect("a card");
    host.call("respondPermission", json!({"entryId": card["id"], "optionId": option})).await;
}

async fn allow_on_its_card(host: &Host, bot: &str) {
    answer_its_card(host, bot, "yes").await;
    common::eventually("it heard the answer", WITHIN, async || {
        shown(host, bot).await.last().is_some_and(|said| said.ends_with("Answered: yes"))
    })
    .await;
}

#[tokio::test]
async fn what_an_own_turn_asks_for_waits_on_a_card() {
    for (tells, asks) in TELLS.map(|tells| (tells, "ask")).into_iter().chain([("kilo", "ask first")]) {
        let host = Host::start().await;
        let bot = host.fixture_bot("Asks", "own_turn_agent.py", tells).await;
        idle_after_prompt(&host, &bot, "go").await;
        wake(&host, &bot, asks);
        allow_on_its_card(&host, &bot).await;
    }
}

/// Kilo gives its goal up then, and says nothing of it.
#[tokio::test]
async fn a_refused_card_of_a_turn_the_agent_doesnt_tell_of_ends_it() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Asks", "own_turn_agent.py", "kilo").await;
    idle_after_prompt(&host, &bot, "go").await;
    wake(&host, &bot, "ask first");
    answer_its_card(&host, &bot, "no").await;
    common::eventually("the bot is idle again", WITHIN, async || idle(&host, &bot).await).await;
}

/// Its own turn begins while the host still ends the one before.
#[tokio::test]
async fn what_an_own_turn_asks_for_right_behind_a_reply_waits_on_a_card() {
    for tells in ["", "qwen", "opencode"] {
        let host = Host::start().await;
        let bot = host.fixture_bot("Asks", "own_turn_agent.py", tells).await;
        host.call("send", json!({"botId": bot, "text": "ask at once", "clientNonce": "n-1"})).await;
        allow_on_its_card(&host, &bot).await;
    }
}

/// Out of usage, the agent's own turn goes on with the bot's next agent, as a message's turn does: that one hears what
/// was done and is asked for the outcome.
#[tokio::test]
async fn an_own_turn_out_of_usage_moves_the_chat_to_the_fallback() {
    moves_to_the_fallback("limit", "about work it had left in the background").await;
}

#[tokio::test]
async fn a_goal_out_of_usage_moves_the_chat_to_a_fallback_that_hears_of_the_goal() {
    moves_to_the_fallback("limit goal", "towards a goal").await;
}

async fn moves_to_the_fallback(said: &str, why: &str) {
    let host = Host::start().await;
    let bot = host.fixture_bot("Claude", "own_turn_agent.py", "").await;
    let fallbacks = json!([{"backend": "codex", "command": common::fixture_command("relay_agent.py", "standin")}]);
    host.call("updateBot", json!({"id": bot, "fallbacks": fallbacks})).await;
    idle_after_prompt(&host, &bot, "run it in the background").await;

    wake(&host, &bot, said);
    common::eventually("the fallback answers", WITHIN, async || shown(&host, &bot).await.len() == 2).await;
    assert_eq!(shown(&host, &bot).await, ["Started.", "standin answered"]);
    let chat = entries(&host, &bot).await;
    assert!(chat.iter().any(|e| e["data"]["agentSwitch"]["reason"] == "usageLimit"), "the chat says why: {chat:?}");
    assert!(!chat.iter().any(|e| e["data"]["style"] == "error"), "and nothing failed: {chat:?}");
    let log = host.log(&bot, "standin.jsonl");
    let prompt = log.iter().find(|r| r["method"] == "session/prompt").expect("the fallback got a prompt");
    let text = prompt["params"]["prompt"][0]["text"].as_str().expect("text is a string");
    for heard in ["run it in the background", "report.txt", why] {
        assert!(text.contains(heard), "{heard:?} isn't in {text}");
    }
}
