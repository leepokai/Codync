//! A routine whose answer ends in a parting `(pass)` says nothing; one that only mentions
//! the word still posts. Both runs are real host turns over ACP, as #506 happened, each a task
//! in the bot's box.

use super::*;

/// Runs #506's shape on `bot` (named `name`), which must stay silent, then a reply that only mentions the word,
/// which must be posted.
async fn quiet_then_loud(host: &Host, bot: &str, name: &str) {
    // A line of reasoning first, then the pass in the same message.
    let quiet = host.save(bot, "quiet", "TRAILING_PASS[Product newsletter]", json!([{"type":"webhook"}]), 30).await;
    host.call("runRoutine", json!({"botId":bot,"id":quiet})).await;
    // The turn really ran: the fake agent logged the prompt it was handed.
    host.wait_event(name, "started", "TRAILING_PASS").await;
    let run = host.wait_status(bot, &quiet, "succeeded").await;
    assert_eq!(run["status"], "succeeded", "{run}");
    assert_eq!(finals(&entries(host, bot).await), 0, "a run that ends in a pass leaves the chat alone");

    common::eventually("a quiet run leaves no completion ID", Duration::from_secs(15), async || {
        let snapshot = common::snapshot(&host.base, &host.token).await;
        common::bot(&snapshot, bot).get("completionReplyId").is_some_and(Value::is_null)
    })
    .await;

    // The same word inside a sentence is an ordinary answer, and it is posted.
    let loud = host.save(bot, "loud", "MENTIONS_PASS[Forward it]", json!([{"type":"webhook"}]), 30).await;
    host.call("runRoutine", json!({"botId":bot,"id":loud})).await;
    host.wait_status(bot, &loud, "succeeded").await;
    common::eventually("the host names the saved completion reply", Duration::from_secs(15), async || {
        let snapshot = common::snapshot(&host.base, &host.token).await;
        let rows = entries(host, bot).await;
        finals(&rows) == 1
            && rows.iter().any(|e| {
                e["kind"] == "agent"
                    && e["data"]["final"] == true
                    && common::bot(&snapshot, bot)["completionReplyId"] == e["id"]
            })
    })
    .await;
}

#[tokio::test]
async fn a_routine_that_ends_in_a_pass_posts_nothing_and_one_that_mentions_it_posts() {
    let host = Host::start().await;
    let bot = host.stable_bot("quiet").await;
    quiet_then_loud(&host, &bot, "quiet").await;
}
