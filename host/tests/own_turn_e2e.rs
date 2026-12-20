//! Turns an agent begins by itself in a bot's own chat (#1329), through a real host and `fixtures/own_turn_agent.py`:
//! Claude Code after work it left in the background, or woken by another of the user's sessions.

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
    assert!(asks["jetbrains"].is_null(), "and for no list of its background work: {asks}");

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
    assert!(common::bot(&host.snapshot().await, &bot)["completionReplyId"].is_string(), "the previous reply was saved");
    wake(&host, &bot, "slow");
    common::eventually("its own turn runs", WITHIN, async || {
        let snapshot = host.snapshot().await;
        let row = common::bot(&snapshot, &bot);
        if row["status"] != "working" {
            return false;
        }
        assert!(row["completionReplyId"].is_null(), "the new turn must not carry the previous reply");
        true
    })
    .await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the turn ended", WITHIN, async || idle(&host, &bot).await).await;
    let calls = host.log(&bot, "calls.jsonl");
    assert!(calls.iter().any(|c| c["cancel"] == "s1"), "the agent was told to stop: {calls:?}");
    idle_after_prompt(&host, &bot, "still there?").await;
}
