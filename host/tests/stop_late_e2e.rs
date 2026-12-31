//! A real host stopping a turn whose agent doesn't end it at once. Where it stops but leaves its prompt unanswered
//! (Kilo), the turn ends within a couple of seconds, not at the 15 s kill, and the next message runs in the same agent
//! process. What one that goes on for a while still says, asks for or calls until then goes nowhere (#1792).

use common::host::Host;
use common::steer::{entries, idle};
use common::{eventually, python_missing};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long the host may take for something it does at once. Its 15 s kill of the agent is not that.
const AT_ONCE: Duration = Duration::from_secs(8);

/// The entries of `bot`'s chat of one kind.
async fn of_kind(host: &Host, bot: &str, kind: &str) -> Vec<Value> {
    entries(host, bot).await.into_iter().filter(|e| e["kind"] == kind).collect()
}

/// What `bot`'s chat says, message by message.
async fn said(host: &Host, bot: &str) -> Vec<String> {
    let messages = of_kind(host, bot, "agent").await;
    messages.iter().map(|e| e["data"]["text"].as_str().expect("a message has a text").to_owned()).collect()
}

/// `bot` (`winding_down_agent.py`) works on a message, and will until it is stopped.
async fn at_work(host: &Host, bot: &str) {
    let before = said(host, bot).await.len();
    host.call("send", json!({"botId": bot, "text": "HOLD"})).await;
    eventually("the agent works", Duration::from_secs(30), async || said(host, bot).await.len() > before).await;
}

/// The agent of `bot`'s stopped turn is done at last, and the turn is over.
async fn ends(host: &Host, bot: &str) {
    std::fs::write(host.workspace(bot).join("end-now"), "").expect("write the flag file");
    eventually("the turn ended", Duration::from_secs(20), async || idle(host, bot).await).await;
}

#[tokio::test]
async fn a_stop_kilo_leaves_unanswered_ends_the_turn_without_killing_it() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Kilo", "late_stop_agent.py", "").await;
    host.reply(&bot, "warm up").await;
    host.call("send", json!({"botId": bot, "text": "HOLD-THIS"})).await;
    eventually("the agent got the prompt", Duration::from_secs(30), async || {
        host.requests(&bot, "session/prompt").len() == 2
    })
    .await;
    let stopped = Instant::now();
    host.call("stop", json!({"botId": bot})).await;
    eventually("the turn ended", Duration::from_secs(20), async || idle(&host, &bot).await).await;
    assert!(stopped.elapsed() < Duration::from_secs(8), "ended by the host's kill after {:?}", stopped.elapsed());
    assert!(
        entries(&host, &bot).await.iter().any(|e| e["kind"] == "notice" && e["data"]["text"] == "Stopped."),
        "it reads as stopped"
    );

    host.reply(&bot, "next").await;
    assert_eq!(host.requests(&bot, "initialize").len(), 1, "the same agent process");
    assert_eq!(host.requests(&bot, "session/cancel").len(), 2, "cancelled again once it took the prompt");
}

#[tokio::test]
async fn what_an_agent_says_and_asks_for_after_a_stop_goes_nowhere() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Slow", "winding_down_agent.py", "").await;
    for (round, which) in ["one that asks first", "one that may do everything"].into_iter().enumerate() {
        if round == 1 {
            host.call("updateBot", json!({"id": bot, "mode": "approveAll"})).await;
        }
        at_work(&host, &bot).await;
        host.call("stop", json!({"botId": bot})).await;
        // The last thing it does before it waits.
        eventually("the agent's question is answered", AT_ONCE, async || {
            host.log(&bot, "responses.jsonl").len() > round
        })
        .await;
        let answer = &host.log(&bot, "responses.jsonl")[round];
        assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled", "{which}: {answer}");
        assert_eq!(common::bot(&host.snapshot().await, &bot)["status"], "working", "{which}: its agent isn't done yet");
        ends(&host, &bot).await;

        assert_eq!(said(&host, &bot).await, vec!["Working on it"; round + 1], "{which}");
        for kind in ["thought", "plan", "permission"] {
            assert_eq!(of_kind(&host, &bot, kind).await, Vec::<Value>::new(), "{which}: a {kind} came after the Stop");
        }
        // What it did all the same is on record.
        let steps = of_kind(&host, &bot, "tool").await;
        assert_eq!(
            steps.iter().filter(|e| e.to_string().contains("Clean up")).count(),
            round + 1,
            "{which}: {steps:?}"
        );
        let notices = of_kind(&host, &bot, "notice").await;
        assert_eq!(notices.iter().filter(|e| e["data"]["text"] == "Stopped.").count(), round + 1, "{which}");
    }
    host.reply(&bot, "next").await;
    assert_eq!(said(&host, &bot).await.last().expect("it answered"), "Got it");
}

#[tokio::test]
async fn an_agent_calls_no_tool_of_codyncs_in_a_turn_that_was_stopped() {
    if python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Slow", "winding_down_agent.py", "").await;
    let tool = |name: &str, arguments: Value| json!({"botId": bot, "name": name, "arguments": arguments});
    let say = |text: &str| tool("send_message", json!({"to": "user", "text": text}));
    at_work(&host, &bot).await;
    host.call("chatCall", say("Halfway there.")).await;
    host.call("stop", json!({"botId": bot})).await;
    for (server, call) in [
        ("chatCall", say("Done after all.")),
        ("chatCall", tool("add_task", json!({"title": "More of it", "brief": "Go on with it."}))),
        ("routineCall", tool("follow_up", json!({"minutes": 1, "note": "Look at it again."}))),
        ("memoryCall", tool("edit_memory", json!({"file": "MEMORY.md", "append": "- It was stopped"}))),
        ("teamCall", tool("list_bots", json!({}))),
        ("computerCall", tool("list_apps", json!({}))),
    ] {
        let refusal = host.refused(server, call.clone()).await;
        assert!(refusal.contains("this turn was stopped"), "{call}: {refusal}");
    }
    ends(&host, &bot).await;
    assert_eq!(said(&host, &bot).await, ["Working on it", "Halfway there."]);

    // The user's next message is worked on as any.
    at_work(&host, &bot).await;
    host.call("chatCall", say("Here again.")).await;
    assert_eq!(said(&host, &bot).await.last().expect("it said so"), "Here again.");
}
