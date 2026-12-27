//! Rewinding a chat through a real host and a fixture agent: the message and everything after it leave the chat, the
//! next message starts a new session told the chat up to there, the bot's folder can go back with it, a running turn is
//! stopped first, and a thread whose waiting card went isn't left waiting on it.

use common::host::Host;
use serde_json::{Value, json};
use std::time::Duration;

/// The chat's entries as a fresh client reads them.
async fn chat(host: &Host, bot: &str) -> Vec<Value> {
    host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("entries").clone()
}

/// The id of the user's message that starts with `text`.
async fn message(host: &Host, bot: &str, text: &str) -> String {
    let entries = chat(host, bot).await;
    let found =
        entries.iter().find(|e| e["kind"] == "user" && e["data"]["text"].as_str().is_some_and(|t| t.starts_with(text)));
    found.unwrap_or_else(|| panic!("no message {text:?} in {entries:?}"))["id"].as_str().expect("an id").to_owned()
}

fn texts(entries: &[Value]) -> Vec<String> {
    entries.iter().filter_map(|e| e["data"]["text"].as_str()).map(str::to_owned).collect()
}

#[tokio::test]
async fn a_rewind_takes_the_chat_and_folder_back_and_goes_on_in_a_new_session() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Rewinds", "rewind_agent.py", "").await;
    host.reply(&bot, "one WRITE a.txt").await;
    host.reply(&bot, "two WRITE b.txt").await;
    let folder = host.workspace(&bot);
    assert!(folder.join("b.txt").exists());

    let two = message(&host, &bot, "two").await;
    let point = host.call("rewindPoint", json!({"botId": bot, "entryId": two})).await;
    assert_eq!(point["folder"], true, "its turn started from a version of the folder");
    let done = host.call("rewind", json!({"botId": bot, "entryId": two, "folder": true})).await;
    assert_eq!(done["text"], "two WRITE b.txt", "the message goes back to the message box");
    assert_eq!(done["folder"], "restored");
    assert!(!folder.join("b.txt").exists(), "what its turn wrote is gone");
    assert!(folder.join("a.txt").exists(), "what came before stays");
    let left = texts(&chat(&host, &bot).await);
    assert!(left.iter().any(|t| t.starts_with("one")), "{left:?}");
    assert!(!left.iter().any(|t| t.contains("two")), "the message and its reply are taken back: {left:?}");

    host.reply(&bot, "three").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "the next message starts a new session");
    let prompt = host.prompts(&bot).pop().expect("a prompt");
    assert!(prompt.contains("rewound"), "{prompt}");
    assert!(prompt.contains("one WRITE a.txt") && !prompt.contains("two WRITE"), "{prompt}");

    // A second rewind to a message that is gone is refused.
    let refused = host.refused("rewind", json!({"botId": bot, "entryId": two})).await;
    assert!(refused.contains("taken back"), "{refused}");
}

#[tokio::test]
async fn a_rewind_stops_the_running_turn_first() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Holds", "rewind_agent.py", "").await;
    host.reply(&bot, "one").await;
    host.call("send", json!({"botId": bot, "text": "two HOLD", "clientNonce": "n-two"})).await;
    common::eventually("the turn runs", Duration::from_secs(30), async || {
        host.prompts(&bot).iter().any(|p| p.contains("HOLD"))
    })
    .await;
    host.call("send", json!({"botId": bot, "text": "three waits", "clientNonce": "n-three"})).await;
    let two = message(&host, &bot, "two").await;
    let done = host.call("rewind", json!({"botId": bot, "entryId": two})).await;
    assert_eq!(done["text"], "two HOLD");
    assert_eq!(done["folder"], "kept");
    assert!(!host.requests(&bot, "session/cancel").is_empty(), "the turn was stopped");
    let left = texts(&chat(&host, &bot).await);
    assert!(!left.iter().any(|t| t.contains("two") || t.contains("three")), "{left:?}");
    // The message that waited never goes out.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!host.prompts(&bot).iter().any(|p| p.contains("three waits")));
}

/// A thread's approval card goes with a rewind of its bot's chat, and no one can answer it any more: its call is
/// refused, or dismissed when the card offers no refusal, so the thread goes on and reports instead of waiting on it for
/// good (#847).
#[tokio::test]
async fn a_rewind_that_takes_a_threads_approval_card_refuses_its_call_and_the_thread_goes_on() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    for (name, brief, answer) in [("Mika", "PERMISSION PERM_DENY", "refused"), ("Nora", "PERMISSION", "dismissed")] {
        let bot = host.fixture_bot(name, "work_agent.py", "").await;
        host.reply(&bot, &format!("ADD Run the suite|{brief}")).await;
        common::eventually("the thread's approval card waits in the chat", Duration::from_secs(30), async || {
            chat(&host, &bot).await.iter().any(|e| e["kind"] == "permission" && e["data"]["status"] == "pending")
        })
        .await;
        let added = message(&host, &bot, "ADD Run the suite").await;
        host.call("rewind", json!({"botId": bot, "entryId": added})).await;
        common::eventually("the thread reports without that call", Duration::from_secs(30), async || {
            texts(&chat(&host, &bot).await).iter().any(|t| t.starts_with("Relayed: ") && t.ends_with(answer))
        })
        .await;
    }
}

/// `bot`'s one task, as its chat's row has it.
async fn task(host: &Host, bot: &str) -> Value {
    common::bot(&host.snapshot().await, bot)["work"][0].clone()
}

/// Adds the task "Pick a branch" to `bot`, whose thread asks the user to choose as its `brief` says, once it asks: the
/// thread.
async fn thread_that_asks(host: &Host, bot: &str, brief: &str) -> String {
    host.reply(bot, &format!("ADD Pick a branch|{brief}")).await;
    common::eventually("the thread asks", Duration::from_secs(30), async || {
        task(host, bot).await["status"] == "needsYou"
    })
    .await;
    task(host, bot).await["thread"].as_str().expect("the task has its thread").to_owned()
}

/// A thread's question goes with a rewind of its bot's chat, and no answer to it comes any more: the thread that rested
/// on it hears so and goes on without one, instead of reading as at work with nothing to move it (#847).
#[tokio::test]
async fn a_rewind_that_takes_a_threads_question_has_the_thread_go_on_without_an_answer() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    let thread = thread_that_asks(&host, &bot, "ASK").await;
    common::eventually("its turn ends on the question", Duration::from_secs(30), async || {
        chat(&host, &thread).await.iter().any(|e| e["kind"] == "agent" && e["data"]["final"] == true)
    })
    .await;
    let added = message(&host, &bot, "ADD Pick a branch").await;
    host.call("rewind", json!({"botId": bot, "entryId": added})).await;
    common::eventually("the thread reports without an answer", Duration::from_secs(30), async || {
        texts(&chat(&host, &bot).await).iter().any(|t| t == "Relayed: Report without an answer")
    })
    .await;
}

/// The same while the turn that asked still runs: the thread hears it once that turn ends, which doesn't end its task
/// with the question for a report (#847).
#[tokio::test]
async fn a_rewind_that_takes_a_question_whose_turn_still_runs_has_the_thread_go_on_after_it() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Mika", "work_agent.py", "").await;
    thread_that_asks(&host, &bot, "ASK HOLD:asked").await;
    let added = message(&host, &bot, "ADD Pick a branch").await;
    host.call("rewind", json!({"botId": bot, "entryId": added})).await;
    common::eventually("the thread works on, needing no one", Duration::from_secs(30), async || {
        task(&host, &bot).await["status"] == "working"
    })
    .await;
    std::fs::write(host.workspace(&bot).join("release-asked"), "").expect("write the fixture's flag");
    common::eventually("the thread reports without an answer", Duration::from_secs(30), async || {
        texts(&chat(&host, &bot).await).iter().any(|t| t == "Relayed: Report without an answer")
    })
    .await;
    assert!(!texts(&chat(&host, &bot).await).iter().any(|t| t.contains("Asked: ")), "the question is no report");
}

/// A thread's sign-in card goes with a rewind of its bot's chat: the message it held goes out again, so its agent, still
/// signed out, asks on a card the user can answer, and the thread goes on once they have signed in (#847).
#[tokio::test]
async fn a_rewind_that_takes_a_threads_sign_in_card_has_the_thread_ask_again() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let command = common::fixture_command("work_agent.py", "");
    let bot = json!({"name": "Mika", "backend": "kimi", "command": command, "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
    host.reply(&bot, "hello").await;
    let signed_out = host.workspace(&bot).join("thread-signedout");
    std::fs::write(&signed_out, "").expect("write the fixture's flag");
    host.reply(&bot, "ADD Login|anything").await;
    let asks = async || {
        let entries = chat(&host, &bot).await;
        entries.iter().find(|e| e["data"]["connectionRequest"]["status"] == "pending").map(|e| e["id"].clone())
    };
    common::eventually("the thread asks to sign in", Duration::from_secs(30), async || asks().await.is_some()).await;
    let first = asks().await;
    let added = message(&host, &bot, "ADD Login").await;
    host.call("rewind", json!({"botId": bot, "entryId": added})).await;
    common::eventually("it asks again on a new card", Duration::from_secs(30), async || {
        let now = asks().await;
        now.is_some() && now != first
    })
    .await;

    // A turn of the agent that ends well says the user signed in.
    std::fs::remove_file(signed_out).expect("remove the fixture's flag");
    host.reply(&bot, "hello again").await;
    common::eventually("the thread reports", Duration::from_secs(30), async || {
        texts(&chat(&host, &bot).await).iter().any(|t| t.starts_with("Relayed: ") && t.contains("Login"))
    })
    .await;
}

/// Whether the chat's last entry is a Stop's "Stopped." notice.
async fn just_stopped(host: &Host, bot: &str) -> bool {
    chat(host, bot).await.last().is_some_and(|e| e["kind"] == "notice" && e["data"]["stopReason"] == "cancelled")
}

#[tokio::test]
async fn up_after_a_stop_brings_the_stopped_message_back_and_only_then() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Stops", "rewind_agent.py", "").await;
    host.reply(&bot, "one WRITE a.txt").await;
    let answered = host.call("recallStopped", json!({"botId": bot})).await;
    assert_eq!(answered["refused"], "gone", "a message answered in full never comes back");

    host.call("send", json!({"botId": bot, "text": "two HOLD", "clientNonce": "n-two"})).await;
    common::eventually("the turn runs", Duration::from_secs(30), async || {
        host.prompts(&bot).iter().any(|p| p.contains("HOLD"))
    })
    .await;
    host.call("send", json!({"botId": bot, "text": "three waits", "clientNonce": "n-three"})).await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the turn stopped", Duration::from_secs(30), async || just_stopped(&host, &bot).await).await;

    let back = host.call("recallStopped", json!({"botId": bot, "draftMerged": false})).await;
    assert_eq!(back["text"], "two HOLD\n\nthree waits", "the stopped message and the one Stop dropped: {back}");
    let left = texts(&chat(&host, &bot).await);
    assert!(left.iter().any(|t| t.starts_with("one")), "{left:?}");
    assert!(!left.iter().any(|t| t.contains("two") || t == "Stopped."), "{left:?}");
    assert!(host.workspace(&bot).join("a.txt").exists(), "the folder stays as it is");
    let again = host.call("recallStopped", json!({"botId": bot})).await;
    assert_eq!(again["refused"], "gone", "nothing stopped is left");

    // A message sent after a Stop ends the moment.
    host.call("send", json!({"botId": bot, "text": "four HOLD", "clientNonce": "n-four"})).await;
    common::eventually("the turn runs", Duration::from_secs(30), async || {
        host.prompts(&bot).iter().any(|p| p.contains("four HOLD"))
    })
    .await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the turn stopped", Duration::from_secs(30), async || just_stopped(&host, &bot).await).await;
    host.reply(&bot, "five").await;
    assert_eq!(host.call("recallStopped", json!({"botId": bot})).await["refused"], "gone");
    let refused = host.refused("recallStopped", json!({"botId": "nope"})).await;
    assert!(refused.contains("unknown bot"), "{refused}");
}

#[tokio::test]
async fn up_after_a_stopped_batch_brings_every_message_of_it_back() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Batches", "rewind_agent.py", "").await;
    host.reply(&bot, "one").await;
    host.call("send", json!({"botId": bot, "text": "two SLOW", "clientNonce": "n-two"})).await;
    common::eventually("the turn runs", Duration::from_secs(30), async || {
        host.prompts(&bot).iter().any(|p| p.contains("SLOW"))
    })
    .await;
    // Both wait for the slow turn, then go out together as one turn.
    host.call("send", json!({"botId": bot, "text": "three", "clientNonce": "n-three"})).await;
    host.call("send", json!({"botId": bot, "text": "four HOLD", "clientNonce": "n-four"})).await;
    common::eventually("the batch runs", Duration::from_secs(30), async || {
        host.prompts(&bot).iter().any(|p| p.contains("three") && p.contains("four HOLD"))
    })
    .await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("the turn stopped", Duration::from_secs(30), async || just_stopped(&host, &bot).await).await;

    let back = host.call("recallStopped", json!({"botId": bot, "draftMerged": false})).await;
    assert_eq!(back["text"], "three\n\nfour HOLD", "every message of the stopped batch: {back}");
    let left = texts(&chat(&host, &bot).await);
    assert!(left.iter().any(|t| t.starts_with("two")), "{left:?}");
    assert!(left.iter().any(|t| t == "Got: two SLOW"), "the answer of the turn before stays: {left:?}");
    assert!(!left.iter().any(|t| t == "three" || t.contains("four")), "{left:?}");
}

#[tokio::test]
async fn up_again_after_a_stopped_message_came_back_leaves_an_older_stop_alone() {
    if common::python_missing() {
        return;
    }
    let host = Host::start().await;
    let bot = host.fixture_bot("Twice", "rewind_agent.py", "").await;
    for (text, nonce) in [("one HOLD", "n-one"), ("two HOLD", "n-two")] {
        host.call("send", json!({"botId": bot, "text": text, "clientNonce": nonce})).await;
        common::eventually("the turn runs", Duration::from_secs(30), async || {
            host.prompts(&bot).iter().any(|p| p.contains(text))
        })
        .await;
        host.call("stop", json!({"botId": bot})).await;
        common::eventually("the turn stopped", Duration::from_secs(30), async || just_stopped(&host, &bot).await).await;
    }
    let back = host.call("recallStopped", json!({"botId": bot})).await;
    assert_eq!(back["text"], "two HOLD", "{back}");
    assert!(just_stopped(&host, &bot).await, "the first Stop's notice is the last entry again");
    let again = host.call("recallStopped", json!({"botId": bot})).await;
    assert_eq!(again["refused"], "gone", "an older stopped turn stays: {again}");
    assert!(texts(&chat(&host, &bot).await).iter().any(|t| t == "one HOLD"));
}
