//! A real host stopping a turn whose agent (Kilo) stops it but leaves its prompt unanswered: the turn ends within a
//! couple of seconds, not at the 15 s kill, and the next message runs in the same agent process.

use common::host::Host;
use common::steer::{entries, idle};
use common::{eventually, python_missing};
use serde_json::json;
use std::time::{Duration, Instant};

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
