//! Compaction and rollover on a real host with disposable data: the host compacting a full conversation at the
//! end of a turn, its loop guard turning to a rollover, the handoff card the user edits or turns down, and a queued
//! compaction or a card the conversation no longer calls for.

use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A fixture bot that Codync summarizes for: Early, since by default the agent decides.
async fn early_bot(host: &Host, name: &str, mode: &str) -> String {
    let bot = host.fixture_bot(name, "instructions_agent.py", mode).await;
    host.call("updateBot", json!({"id": bot, "compaction": "early"})).await;
    bot
}

/// Waits until the bot's chat has a notice with this field, and returns the newest one.
async fn notice(host: &Host, bot: &str, field: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let history = host.call("history", json!({"botId": bot})).await;
        if let Some(e) = history["entries"]
            .as_array()
            .expect("entries is a list")
            .iter()
            .rev()
            .find(|e| e["data"][field].is_object())
        {
            return e.clone();
        }
        assert!(Instant::now() < deadline, "no {field} notice: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_full_conversation_is_compacted_with_its_keep_list() {
    let host = Host::start().await;
    let claude = early_bot(&host, "Claude-like", "claude").await;
    host.reply(&claude, "hello").await;
    host.write_memory(Some(&claude), "MEMORY.md", "- Allergic to peanuts\n");
    host.reply(&claude, "USAGE 210000 SIZE 1000000").await;
    let line = notice(&host, &claude, "compaction").await;
    assert_eq!(line["data"]["compaction"]["byHost"], true);
    assert_eq!(line["data"]["compaction"]["summary"], "Summary 1: the user is planning a trip.");
    let prompts = host.prompts(&claude);
    let compact = prompts.iter().find(|p| p.starts_with("/compact")).unwrap();
    assert!(compact.starts_with("/compact When your context is summarized"), "Claude gets the keep-list: {compact}");
    // The compaction is the rebase: the agent stops, and the next message reopens the session with its instructions
    // rendered anew, the memory that changed since it opened among them, so the message itself names nothing again.
    host.reply(&claude, "thanks").await;
    let prompts = host.prompts(&claude);
    let next = prompts.last().unwrap();
    assert!(!next.contains("Memory updated") && !next.contains("<bot_profile>"), "{next}");
    let loads = host.requests(&claude, "session/load");
    assert_eq!(loads.len(), 1, "stopped and reopened once");
    assert!(loads[0].to_string().contains("Allergic to peanuts"), "the memory is in its opening: {}", loads[0]);

    let codex = early_bot(&host, "Codex-like", "codex").await;
    host.reply(&codex, "USAGE 150000 SIZE 200000").await;
    notice(&host, &codex, "compaction").await;
    assert!(host.prompts(&codex).iter().any(|p| p == "/compact"), "Codex's keep-list is in its config");
}

/// A summary that leaves 154k in a conversation set to 200k had Claude Code summarize every few calls until it gave up,
/// blaming a large file (#1626).
#[tokio::test]
async fn a_size_too_small_for_what_a_summary_leaves_is_raised_and_named_when_claude_gives_up() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Claude-like", "instructions_agent.py", "claude").await;
    host.call("updateBot", json!({"id": bot, "compaction": 200_000})).await;
    host.reply(&bot, "USAGE 20000 SIZE 1000000").await;
    host.reply(&bot, "COMPACT_NOW USAGE 60000 SIZE 1000000").await;
    host.reply(&bot, "hello").await;
    assert!(host.requests(&bot, "session/load").is_empty(), "a summary that made room changes nothing");

    let text = "COMPACT_NOW USAGE 154000 SIZE 1000000 THRASH";
    host.call("send", json!({"botId": bot, "text": text, "clientNonce": "n-thrash"})).await;
    let (mut entries, mut failed) = (Value::Null, String::new());
    common::eventually("the turn to fail", Duration::from_secs(30), async || {
        entries = host.call("history", json!({"botId": bot})).await["entries"].clone();
        let notice = entries.as_array().expect("entries is a list").iter().find(|e| e["data"]["stopReason"] == "error");
        failed = notice.and_then(|e| e["data"]["text"].as_str()).unwrap_or_default().to_owned();
        !failed.is_empty()
    })
    .await;
    assert!(failed.contains("the 200K set in “Summarize long chats” is too small"), "{failed}");
    assert!(failed.contains("summarized at 290K") && !failed.contains("file"), "{failed}");
    assert!(entries.to_string().contains("A summary still left about 154K tokens"), "{entries}");

    host.reply(&bot, "go on").await;
    let loads = host.requests(&bot, "session/load");
    assert_eq!(loads.len(), 1, "the same conversation, on an agent started again");
    let settings = &loads[0]["params"]["_meta"]["claudeCode"]["options"]["settings"];
    assert_eq!(settings["autoCompactWindow"], 290_000);
    let shown = common::bot(&host.snapshot().await, &bot).clone();
    assert_eq!(shown["compaction"], 200_000, "the user's choice stays as they set it");
}

/// Claude Code tells its window only as a turn ends: a size raised in a session's first turn waits for it, as the window
/// may hold no larger one.
#[tokio::test]
async fn a_size_is_raised_once_the_window_is_known_to_hold_a_larger_one() {
    let host = Host::start().await;
    let raised = async |window: u64| {
        let bot = host.fixture_bot("New", "instructions_agent.py", "claude").await;
        host.call("updateBot", json!({"id": bot, "compaction": 200_000})).await;
        host.reply(&bot, "COMPACT_NOW USAGE 154000 SIZE 0").await;
        assert!(!says_raised(&host, &bot).await, "the window isn't known yet");
        host.reply(&bot, &format!("USAGE 160000 SIZE {window}")).await;
        host.reply(&bot, "go on").await;
        says_raised(&host, &bot).await
    };
    assert!(!raised(200_000).await, "200k is all this window holds");
    assert!(raised(1_000_000).await);
}

/// Claude Code takes no size under 100k, so its own compactions don't come from one.
#[tokio::test]
async fn a_size_claude_code_does_not_take_is_never_raised() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Small", "instructions_agent.py", "claude").await;
    host.call("updateBot", json!({"id": bot, "compaction": 50_000})).await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    host.reply(&bot, "COMPACT_NOW USAGE 30000 SIZE 1000000").await;
    host.reply(&bot, "go on").await;
    assert!(!says_raised(&host, &bot).await);
    assert!(host.requests(&bot, "session/load").is_empty(), "the agent isn't started again");
}

/// Whether the chat says that its size was raised.
async fn says_raised(host: &Host, bot: &str) -> bool {
    host.call("history", json!({"botId": bot})).await.to_string().contains("A summary still left about")
}

/// A gateway's Responses stream announces itself before the model answers, so the adapter reports zero use; an agent
/// that never reports compactions must not have that zero read as one (issue #496).
#[tokio::test]
async fn a_stream_that_reports_zero_use_is_not_a_compaction() {
    let host = Host::start().await;
    let silent = host.fixture_bot("Silent", "instructions_agent.py", "silent").await;
    host.reply(&silent, "USAGE 26247 SIZE 200000").await;
    host.reply(&silent, "USAGE 0 SIZE 200000").await;
    host.reply(&silent, "USAGE 27643 SIZE 200000").await;
    let history = host.call("history", json!({"botId": silent})).await;
    assert!(
        !history["entries"].as_array().unwrap().iter().any(|e| e["data"]["compaction"].is_object()),
        "a zero reading is not a compaction: {history}"
    );
}

#[tokio::test]
async fn the_users_threshold_decides_when_the_host_compacts() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Roomy", "instructions_agent.py", "claude").await;
    let shown = common::bot(&host.snapshot().await, &bot).clone();
    assert!(shown["compaction"].is_null(), "a custom command shows it once it runs Claude");
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    let deadline = Instant::now() + Duration::from_secs(10);
    let shown = loop {
        let shown = common::bot(&host.snapshot().await, &bot).clone();
        if !shown["compactionTokens"].is_null() || Instant::now() > deadline {
            break shown;
        }
    };
    assert_eq!(shown["compaction"], "off", "by default the agent decides");
    assert_eq!(
        shown["compactionTokens"],
        json!({"min": 50_000, "max": 960_000, "step": 10_000, "presets": (1..=9).map(|n| n * 100_000).collect::<Vec<u64>>()})
    );

    host.call("updateBot", json!({"id": bot, "compaction": 300_000})).await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    host.reply(&bot, "still short of it").await;
    assert!(!host.prompts(&bot).iter().any(|p| p.starts_with("/compact")), "200k is short of the user's 300k");
    host.reply(&bot, "USAGE 300000 SIZE 1000000").await;
    notice(&host, &bot, "compaction").await;

    let auto = host.fixture_bot("Auto", "instructions_agent.py", "codex").await;
    host.reply(&auto, "USAGE 950000 SIZE 1000000").await;
    host.reply(&auto, "next").await;
    assert!(!host.prompts(&auto).iter().any(|p| p == "/compact"), "by default left to the agent's own compaction");
    assert!(host.refused("updateBot", json!({"id": auto, "compaction": 123_456})).await.contains("multiple of"));
}

/// Waits until the bot offers sizes to summarize at, which it does once its agent reported its window (an ACP agent gets
/// *Summarize long chats* itself only then).
async fn offered(host: &Host, bot: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while common::bot(&host.snapshot().await, bot)["compactionTokens"].is_null() {
        assert!(Instant::now() < deadline, "the setting never showed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Any ACP agent that reports its context use gets the setting: one that lists a command for it (Qwen Code's
/// `/compress`) is compacted with that, one that lists none goes on in a new session that hears Codync's recap.
#[tokio::test]
async fn an_acp_agent_is_compacted_with_its_own_command_or_rolled_over() {
    let host = Host::start().await;
    let qwen = host.fixture_bot("Qwen-like", "instructions_agent.py", "listing").await;
    assert!(common::bot(&host.snapshot().await, &qwen)["compaction"].is_null(), "not before it tells its window");
    host.reply(&qwen, "USAGE 10000 SIZE 1000000").await;
    offered(&host, &qwen).await;
    host.call("updateBot", json!({"id": qwen, "compaction": "early"})).await;
    host.reply(&qwen, "USAGE 210000 SIZE 1000000").await;
    let line = notice(&host, &qwen, "compaction").await;
    assert_eq!(line["data"]["compaction"]["byHost"], true);
    assert!(host.prompts(&qwen).iter().any(|p| p == "/compress"), "its own command: {:?}", host.prompts(&qwen));

    let plain = host.fixture_bot("Plain", "instructions_agent.py", "silent").await;
    host.reply(&plain, "USAGE 10000 SIZE 1000000").await;
    offered(&host, &plain).await;
    host.call("updateBot", json!({"id": plain, "compaction": "early"})).await;
    host.reply(&plain, "USAGE 210000 SIZE 1000000").await;
    host.reply(&plain, "Where were we?").await;
    assert!(!host.prompts(&plain).iter().any(|p| p.starts_with('/')), "nothing to compact with");
    assert_eq!(host.requests(&plain, "session/new").len(), 2, "a new session");
    let last = host.prompts(&plain).last().unwrap().clone();
    assert!(last.contains("USAGE 210000") && last.contains("Where were we?"), "it hears the chat so far: {last}");
}

/// An agent whose compaction shows neither in a `compaction_update` nor in its usage during the command's turn still
/// compacted: that counts once, and the lower usage it reports on the next prompt settles it instead of counting again.
#[tokio::test]
async fn an_unconfirmed_compaction_counts_once() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Quiet", "instructions_agent.py", "quiet").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    offered(&host, &bot).await;
    host.call("updateBot", json!({"id": bot, "compaction": "early"})).await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    let line = notice(&host, &bot, "compaction").await;
    assert_eq!(line["data"]["compaction"]["byHost"], true);
    host.reply(&bot, "USAGE 30000 SIZE 1000000").await;
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let notices = entries.iter().filter(|e| e["data"]["compaction"].is_object()).count();
    assert_eq!(notices, 1, "one compaction, one notice: {history}");
    assert_eq!(host.prompts(&bot).iter().filter(|p| *p == "/compress").count(), 1, "{:?}", host.prompts(&bot));
}

#[tokio::test]
async fn a_size_reaches_claude_code_at_the_rebase() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Sized", "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    // The settings of the latest session the agent opened (`session/new` or `session/load` after a restart).
    let window = || {
        let opened = |r: &&Value| r["method"] == "session/new" || r["method"] == "session/load";
        let log = host.log(&bot, "requests.jsonl");
        let last = log.iter().rev().find(opened).expect("a session").clone();
        last["params"]["_meta"]["claudeCode"]["options"]["settings"]["autoCompactWindow"].clone()
    };
    let starts = || host.requests(&bot, "initialize").len();
    assert_eq!((window(), starts()), (Value::Null, 1), "Auto leaves Claude Code's own");

    // Read when the agent starts: the size waits for the rebase (here the user's own compaction), not the next turn.
    host.call("updateBot", json!({"id": bot, "compaction": 300_000})).await;
    host.reply(&bot, "next").await;
    assert_eq!((window(), starts()), (Value::Null, 1), "the warm session keeps its process");
    host.call("send", json!({"botId": bot, "text": "/compact"})).await;
    host.reply(&bot, "after").await;
    assert_eq!((window(), starts()), (json!(300_000), 2), "started again after the rebase, with the size");

    host.call("updateBot", json!({"id": bot, "compaction": "off"})).await;
    host.call("send", json!({"botId": bot, "text": "/compact"})).await;
    host.reply(&bot, "again").await;
    assert_eq!((window(), starts()), (Value::Null, 3));
}

#[tokio::test]
async fn auto_shows_the_size_claude_code_compacts_at_by_the_users_settings() {
    let config = std::env::temp_dir().join(format!("codync-claude-config-{}", std::process::id()));
    std::fs::create_dir_all(&config).expect("config folder");
    std::fs::write(config.join("settings.json"), r#"{"autoCompactWindow": 400000}"#).expect("settings");
    let host = Host::start_with(&[("CLAUDE_CONFIG_DIR", config.as_os_str())]).await;
    let bot = host.fixture_bot("Own size", "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    let own = async || common::bot(&host.snapshot().await, &bot)["agentCompactSize"].clone();
    assert_eq!(own().await, 400_000, "read before the turn");

    // Edited meanwhile: the next turn reads it again.
    std::fs::write(config.join("settings.json"), r#"{"autoCompactWindow": "auto"}"#).expect("settings");
    host.reply(&bot, "again").await;
    assert_eq!(own().await, Value::Null, "auto: no number to show");

    // A model's own size wins over the top-level one; `default` is looked up by the model its description names, as
    // in Claude Code's list.
    let list = json!({"at": 0, "list": {"models": [
        {"id": "default", "name": "Default (recommended)", "description": "Opus 5.5"},
        {"id": "sonnet", "name": "Sonnet 5.5", "description": "Most efficient for simpler tasks"},
    ]}});
    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
    db.execute("INSERT OR REPLACE INTO kv(k, v) VALUES('models.claude/', ?1)", [list.to_string()]).expect("a list");
    let settings = json!({"autoCompactWindow": 200_000, "modelSettings": {
        "claude-opus-5-5": {"autoCompactWindow": 400_000},
    }});
    std::fs::write(config.join("settings.json"), settings.to_string()).expect("settings");
    host.reply(&bot, "per model").await;
    assert_eq!(own().await, 400_000, "the default model's entry");

    // Another model's size isn't known until its turn reads it.
    host.call("updateBot", json!({"id": bot, "model": "sonnet"})).await;
    common::eventually("dropped with the model", Duration::from_secs(10), async || own().await.is_null()).await;
    host.reply(&bot, "on sonnet").await;
    assert_eq!(own().await, 200_000, "no entry of its own: the top-level size");
    let _ = std::fs::remove_dir_all(&config);
}

#[tokio::test]
async fn compacting_too_often_turns_into_a_rollover_the_user_can_edit_or_turn_down() {
    let host = Host::start().await;
    let bot = early_bot(&host, "Busy", "codex").await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    notice(&host, &bot, "compaction").await;
    // Full again right after a compaction: compacting again wouldn't help.
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    let card = notice(&host, &bot, "handoff").await;
    assert_eq!(card["data"]["handoff"]["status"], "draft");
    let text = card["data"]["handoff"]["text"].as_str().unwrap();
    assert!(text.starts_with("<handoff>") && text.contains("USAGE 210000"), "{text}");

    host.call("editHandoff", json!({"entryId": card["id"], "text": "<handoff>We were booking a train.</handoff>"}))
        .await;
    host.reply(&bot, "Which seat did we pick?").await;
    let news = host.requests(&bot, "session/new");
    assert_eq!(news.len(), 2, "a new conversation");
    let last = host.prompts(&bot).last().unwrap().clone();
    assert!(last.contains("We were booking a train.") && last.contains("Which seat did we pick?"), "{last}");
    let card = host.call("history", json!({"botId": bot})).await["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == card["id"])
        .unwrap()
        .clone();
    assert_eq!(card["data"]["handoff"]["status"], "sent");
    assert!(host.refused("editHandoff", json!({"entryId": card["id"], "text": "late"})).await.contains("moved on"));

    // Turned down: the conversation carries on.
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    notice(&host, &bot, "compaction").await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    let card = host.call("history", json!({"botId": bot})).await["entries"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|e| e["data"]["handoff"]["status"] == "draft")
        .unwrap()
        .clone();
    host.call("keepConversation", json!({"entryId": card["id"]})).await;
    host.reply(&bot, "carry on").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "same conversation");
    assert!(!host.prompts(&bot).last().unwrap().contains("<handoff>"));
}

/// The chat goes on in its first conversation, and no new one was offered.
async fn same_conversation(host: &Host, bot: &str) {
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    assert!(!entries.iter().any(|e| e["data"]["handoff"].is_object()), "a new conversation was offered: {history}");
    assert_eq!(host.requests(bot, "session/new").len(), 1, "the same conversation");
}

/// What a compaction left is what the agent reports after it, never the size from before: a conversation that fills up
/// again several turns later is compacted again, not started over.
#[tokio::test]
async fn a_conversation_that_fills_up_again_is_compacted_again() {
    let host = Host::start().await;
    let bot = early_bot(&host, "Long", "claude").await;
    host.reply(&bot, "USAGE 200974 SIZE 1000000").await;
    notice(&host, &bot, "compaction").await;
    for used in [59_000, 80_000, 110_000, 140_000, 170_000, 201_000] {
        host.reply(&bot, &format!("USAGE {used} SIZE 1000000")).await;
    }
    reaches_agent(&host, &bot, "next").await;
    assert_eq!(compactions(&host, &bot), 2);
    same_conversation(&host, &bot).await;
}

/// The user's own `/compact` is a turn of the chat, which ends with no use reported: it isn't still as full as before.
#[tokio::test]
async fn the_users_own_compaction_is_not_followed_by_a_new_conversation() {
    let host = Host::start().await;
    let bot = host.fixture_bot("By hand", "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    host.call("updateBot", json!({"id": bot, "compaction": "early"})).await;
    host.reply(&bot, "COMPACT_NOW").await;
    reaches_agent(&host, &bot, "next").await;
    notice(&host, &bot, "compaction").await;
    same_conversation(&host, &bot).await;
}

#[tokio::test]
async fn turning_summaries_off_withdraws_a_fresh_conversation_already_drafted() {
    let host = Host::start().await;
    let bot = early_bot(&host, "Changed", "codex").await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    notice(&host, &bot, "compaction").await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    let card = notice(&host, &bot, "handoff").await;
    assert_eq!(card["data"]["handoff"]["status"], "draft");

    host.call("updateBot", json!({"id": bot, "compaction": "off"})).await;
    common::eventually("the card was withdrawn", Duration::from_secs(10), async || {
        common::steer::entry(&host, &bot, card["id"].as_str().unwrap()).await["data"]["handoff"]["status"] == "kept"
    })
    .await;
    host.reply(&bot, "carry on").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 1, "same conversation");
    assert!(!host.prompts(&bot).last().unwrap().contains("<handoff>"));
}

#[tokio::test]
async fn a_new_session_carries_no_fresh_conversation_already_drafted() {
    let host = Host::start().await;
    let bot = early_bot(&host, "Fresh", "codex").await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    notice(&host, &bot, "compaction").await;
    host.reply(&bot, "USAGE 210000 SIZE 1000000").await;
    let card = notice(&host, &bot, "handoff").await;
    assert_eq!(card["data"]["handoff"]["status"], "draft");

    host.call("newSession", json!({"botId": bot})).await;
    host.reply(&bot, "something else").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "a new conversation");
    assert!(!host.prompts(&bot).last().unwrap().contains("<handoff>"), "the old one's summary stays behind");
    let card = common::steer::entry(&host, &bot, card["id"].as_str().unwrap()).await;
    assert_eq!(card["data"]["handoff"]["status"], "kept", "the card is settled without being sent");
}

/// Holds a turn that fills the conversation, queues "second" (held too) behind it and lets the first end: the
/// compaction it called for waits in the queue while "second" runs.
async fn compaction_queued_behind_a_turn(host: &Host, bot: &str) {
    host.call("send", json!({"botId": bot, "text": "USAGE 210000 SIZE 1000000 HOLD"})).await;
    prompted(host, bot, 1).await;
    let second = host.call("send", json!({"botId": bot, "text": "second HOLD"})).await;
    assert_eq!(second["entry"]["data"]["status"], "queued");
    release(host, bot);
    prompted(host, bot, 2).await;
}

async fn prompted(host: &Host, bot: &str, prompts: usize) {
    common::eventually("the agent got the prompt", Duration::from_secs(30), async || {
        host.prompts(bot).len() == prompts
    })
    .await;
}

/// Ends the bot's held turn (`HOLD` in `instructions_agent.py`).
fn release(host: &Host, bot: &str) {
    std::fs::write(host.home.join("bots").join(bot).join("workspace").join("release"), "")
        .expect("write the test file");
}

/// Sends `text` and waits until the agent has it, after everything queued before it.
async fn reaches_agent(host: &Host, bot: &str, text: &str) {
    host.call("send", json!({"botId": bot, "text": text})).await;
    common::eventually("the agent got the message", Duration::from_secs(30), async || {
        host.prompts(bot).last().is_some_and(|p| p.contains(text))
    })
    .await;
}

fn compactions(host: &Host, bot: &str) -> usize {
    host.prompts(bot).iter().filter(|p| p.starts_with("/compact")).count()
}

#[tokio::test]
async fn a_queued_compaction_runs_only_while_still_due() {
    let host = Host::start().await;
    // The second turn queues another compaction, but the first one makes room.
    let busy = early_bot(&host, "Busy", "codex").await;
    compaction_queued_behind_a_turn(&host, &busy).await;
    release(&host, &busy);
    notice(&host, &busy, "compaction").await;
    reaches_agent(&host, &busy, "third").await;
    assert_eq!(compactions(&host, &busy), 1);

    // Summaries turned off while it waits.
    let off = early_bot(&host, "Off", "codex").await;
    compaction_queued_behind_a_turn(&host, &off).await;
    host.call("updateBot", json!({"id": off, "compaction": "off"})).await;
    release(&host, &off);
    reaches_agent(&host, &off, "third").await;
    assert_eq!(compactions(&host, &off), 0);
}

/// The store in a host's `home`, and the key it records the bot's conversation in its first session under.
fn record(home: &Path, bot: &str) -> (rusqlite::Connection, String) {
    let db = rusqlite::Connection::open(home.join("codync.db")).expect("the host's store");
    (db, format!("compaction.{bot}.s1"))
}

/// What the host has recorded of the bot's conversation.
fn conversation(home: &Path, bot: &str) -> Value {
    let (db, key) = record(home, bot);
    let found = db.query_row("SELECT v FROM kv WHERE k = ?1", [key], |row| row.get::<_, String>(0));
    found.map_or(Value::Null, |v| serde_json::from_str(&v).expect("a record"))
}

fn minutes_ago(minutes: u64) -> u128 {
    let then = SystemTime::now() - Duration::from_secs(minutes * 60);
    then.duration_since(UNIX_EPOCH).expect("after 1970").as_millis()
}

/// A turn that leaves `used` tokens in use, then `minutes` with nobody there: once the host has recorded the turn, its
/// end is moved back in that record.
async fn left_alone(host: &Host, bot: &str, used: u64, minutes: u64) {
    left_alone_after(host, bot, &format!("USAGE {used} SIZE 1000000"), used, minutes).await;
}

/// [`left_alone`], after the message `text`.
async fn left_alone_after(host: &Host, bot: &str, text: &str, used: u64, minutes: u64) {
    host.reply(bot, text).await;
    common::eventually("the turn is recorded", Duration::from_secs(10), async || {
        let c = conversation(&host.home, bot);
        c["used"] == used && c["lastTurn"].as_u64().is_some_and(|at| u128::from(at) > minutes_ago(1))
    })
    .await;
    away(&host.home, bot, minutes);
}

fn away(home: &Path, bot: &str, minutes: u64) {
    let mut c = conversation(home, bot);
    c["lastTurn"] = json!(minutes_ago(minutes));
    let (db, key) = record(home, bot);
    let moved = db.execute("UPDATE kv SET v = ?2 WHERE k = ?1", [key, c.to_string()]);
    assert_eq!(moved.expect("the record is moved back"), 1);
}

/// A host that keeps its own clock, which a test's leaves off, and looks every second whether an idle chat is due. An
/// agent whose work ended gets a second to begin a turn about it.
async fn host_with_its_clock() -> Host {
    let env = [("CODYNC_BUILT_IN_SCHEDULES", "on"), ("CODYNC_IDLE_STOP_SECS", "1"), ("CODYNC_OWN_TURN_WAIT_SECS", "1")];
    let host = Host::start_with(&env.map(|(name, value)| (name, OsStr::new(value)))).await;
    host.scripted_lead("instructions_agent.py", "claude").await;
    host
}

/// A Claude Code bot on `tests/fixtures/<fixture>`, whose compact command is known while its agent isn't running.
async fn claude_bot(host: &Host, fixture: &str, args: &str) -> String {
    bot_of(host, "claude", fixture, args).await
}

/// A bot of the agent `backend` on `tests/fixtures/<fixture>`.
async fn bot_of(host: &Host, backend: &str, fixture: &str, args: &str) -> String {
    let command = common::fixture_command(fixture, args);
    let bot = json!({"name": "Idle", "backend": backend, "command": command, "connectors": [], "notify": false});
    let created = host.call("createBot", bot).await;
    created["bot"]["id"].as_str().expect("the new bot").to_owned()
}

/// *Compact while idle* at the time and from the size the user chose: not before either, then once, in an agent started
/// for it where none runs (the host was off as the time came), and not again however long the chat is left after that.
#[tokio::test]
async fn an_idle_chat_is_compacted_once_at_the_users_own_time_and_size() {
    let mut host = host_with_its_clock().await;
    let bot = claude_bot(&host, "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    offered(&host, &bot).await;
    host.call("updateBot", json!({"id": bot, "idleCompactionAfter": 120, "idleCompactionSize": 80_000})).await;

    left_alone(&host, &bot, 70_000, 130).await;
    host.reply(&bot, "back").await;
    assert_eq!(compactions(&host, &bot), 0, "70k is short of the user's 80k");
    left_alone(&host, &bot, 90_000, 110).await;
    host.reply(&bot, "back again").await;
    assert_eq!(compactions(&host, &bot), 0, "110 minutes is short of the user's two hours");

    left_alone(&host, &bot, 90_000, 110).await;
    let starts = host.requests(&bot, "initialize").len();
    host.restart(|home| away(home, &bot, 121)).await;
    let line = notice(&host, &bot, "compaction").await;
    assert_eq!(line["data"]["compaction"]["byHost"], true);
    assert_eq!(host.requests(&bot, "initialize").len(), starts + 1, "an agent started for it");

    left_alone(&host, &bot, 30_000, 600).await;
    reaches_agent(&host, &bot, "much later").await;
    assert_eq!(compactions(&host, &bot), 1, "{:?}", host.prompts(&bot));
}

/// A summary that left the chat this full had its size raised (#1626), which the agent takes as it next starts: the user's
/// next message brings it. Until then the chat is compacted neither for that change nor for its size, as another summary
/// would free nothing.
#[tokio::test]
async fn an_idle_chat_whose_size_was_raised_gets_it_with_the_next_message_and_no_other_compaction() {
    let host = host_with_its_clock().await;
    let bot = claude_bot(&host, "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    offered(&host, &bot).await;
    let settings = json!({"id": bot, "compaction": 200_000, "idleCompactionAfter": 120, "idleCompactionSize": 80_000});
    host.call("updateBot", settings).await;

    left_alone_after(&host, &bot, "COMPACT_NOW USAGE 154000 SIZE 1000000", 154_000, 130).await;
    assert!(says_raised(&host, &bot).await);
    reaches_agent(&host, &bot, "back").await;
    assert_eq!(compactions(&host, &bot), 0, "{:?}", host.prompts(&bot));
    let loads = host.requests(&bot, "session/load");
    let settings = &loads.last().expect("the session reopened")["params"]["_meta"]["claudeCode"]["options"]["settings"];
    assert_eq!(settings["autoCompactWindow"], 290_000);
}

/// By the recommended size a chat isn't compacted over and over for little: one compacted before is left as it is until it
/// holds 100k more than that left, then compacted once more.
#[tokio::test]
async fn an_idle_chat_compacted_before_waits_for_100k_more() {
    let host = host_with_its_clock().await;
    let bot = claude_bot(&host, "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    offered(&host, &bot).await;
    // Each turn reports an hour's cache, so the chat is due from 55 minutes on.
    let left = async |used: u64, minutes: u64| {
        left_alone_after(&host, &bot, &format!("USAGE {used} SIZE 1000000 WROTE 1h"), used, minutes).await;
    };
    let compacted = async |times: usize| {
        common::eventually("the idle chat is compacted", Duration::from_secs(20), async || {
            compactions(&host, &bot) == times
        })
        .await;
    };

    left(150_000, 57).await;
    compacted(1).await;
    left(30_000, 1).await;
    left(120_000, 57).await;
    common::eventually("it is looked at and left alone", Duration::from_secs(20), async || {
        conversation(&host.home, &bot)["littleNew"] == true
    })
    .await;
    assert_eq!(compactions(&host, &bot), 1, "90k more than the 30k that were left: {:?}", host.prompts(&bot));

    left(130_000, 57).await;
    compacted(2).await;
}

/// What an agent reads only as it starts waits while the chat's cache lasts, and comes with the first message after that:
/// in the same conversation, which is never compacted for it.
#[tokio::test]
async fn a_size_that_waited_comes_once_the_cache_is_gone_without_a_compaction() {
    let host = Host::start().await;
    let bot = claude_bot(&host, "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000 WROTE 1h").await;
    offered(&host, &bot).await;
    host.call("updateBot", json!({"id": bot, "compaction": 300_000})).await;

    left_alone(&host, &bot, 150_000, 50).await;
    host.reply(&bot, "back within the hour").await;
    assert_eq!(host.requests(&bot, "initialize").len(), 1, "the warm session keeps its process");

    left_alone(&host, &bot, 150_000, 61).await;
    host.reply(&bot, "back later").await;
    let loads = host.requests(&bot, "session/load");
    assert_eq!((host.requests(&bot, "initialize").len(), loads.len()), (2, 1), "started again, the session reopened");
    let settings = &loads[0]["params"]["_meta"]["claudeCode"]["options"]["settings"];
    assert_eq!(settings["autoCompactWindow"], 300_000);
    assert_eq!((host.requests(&bot, "session/new").len(), compactions(&host, &bot)), (1, 0), "nothing was summarized");
}

/// The recommended time follows the most exact source there is: what the provider's pages say until a turn of the chat
/// reports what its cache writes were for, then that, both in the apps' words and in when the chat is compacted.
#[tokio::test]
async fn the_recommended_time_follows_what_the_chats_turns_report() {
    let host = Host::start().await;
    let command = common::fixture_command("instructions_agent.py", "claude");
    let claude = json!({"name": "Reports", "backend": "claude", "command": command, "connectors": [], "notify": false});
    let created = host.call("createBot", claude).await;
    let bot = created["bot"]["id"].as_str().expect("the new bot").to_owned();
    let shown = async || common::bot(&host.snapshot().await, &bot)["idleCompactionAdvice"]["time"].clone();
    // An hour on a plan, five minutes with a key: which one this computer has isn't the test's.
    let stated = shown().await["reason"].as_str().expect("a reason").to_owned();
    assert!(stated.starts_with("Anthropic's docs ("), "{stated}");

    let reports = async |time: &str, recommended: &str, reason: &str| {
        host.reply(&bot, &format!("WROTE {time}")).await;
        common::eventually("the apps say what the turn reported", Duration::from_secs(10), async || {
            let time = shown().await;
            time["text"] == recommended && time["reason"] == reason
        })
        .await;
    };
    reports("1h", "55 minutes", "Claude Code reports that this chat's cache lasts 1 hour.").await;
    left_alone(&host, &bot, 150_000, 10).await;
    reaches_agent(&host, &bot, "back").await;
    assert_eq!(compactions(&host, &bot), 0, "still cached: {:?}", host.prompts(&bot));

    reports("5m", "When you come back", "Claude Code reports that this chat's cache lasts 5 minutes.").await;
    left_alone(&host, &bot, 150_000, 10).await;
    reaches_agent(&host, &bot, "back again").await;
    assert_eq!(compactions(&host, &bot), 1, "gone by then: {:?}", host.prompts(&bot));
}

/// An agent that compacts the chat by itself while no turn runs is heard: the chat says so, and Codync doesn't compact
/// it a second time for the size it had before.
#[tokio::test]
async fn a_compaction_the_agent_ran_at_rest_is_not_run_again() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Own idle", "instructions_agent.py", "claude").await;
    host.reply(&bot, "USAGE 10000 SIZE 1000000").await;
    offered(&host, &bot).await;
    host.call("updateBot", json!({"id": bot, "idleCompactionAfter": 30})).await;
    left_alone(&host, &bot, 150_000, 10).await;
    std::fs::write(host.workspace(&bot).join("compact"), "").expect("tell the agent to compact");
    let line = notice(&host, &bot, "compaction").await;
    assert_eq!(line["data"]["compaction"]["byHost"], false, "the agent's own");
    common::eventually("the smaller chat is recorded", Duration::from_secs(10), async || {
        conversation(&host.home, &bot)["used"] != 150_000
    })
    .await;
    away(&host.home, &bot, 60);
    reaches_agent(&host, &bot, "back").await;
    assert_eq!(compactions(&host, &bot), 0, "{:?}", host.prompts(&bot));
}

/// A bot on `waiting_agent.py`, compacted from 100k tokens in use once it was left alone for 30 minutes.
async fn waiting_bot(host: &Host) -> String {
    let bot = claude_bot(host, "waiting_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "idleCompactionAfter": 30, "idleCompactionSize": 100_000})).await;
    bot
}

/// Tells the bot's waiting agent what comes next: a file in its folder.
fn tell_waiting(host: &Host, bot: &str, next: &str) {
    std::fs::write(host.workspace(bot).join(next), "").expect("tell the agent");
}

/// Waits until `chat` (a bot's own or a thread's) has an entry with just this text.
async fn says(host: &Host, chat: &str, text: &str) {
    common::eventually(text, Duration::from_secs(30), async || {
        common::steer::entries(host, chat).await.iter().any(|e| e["data"]["text"] == text)
    })
    .await;
}

/// The conversation of `chat` (a bot's own or a thread's) that waits for its work was left alone for an hour, with 150k
/// tokens in use and many turns since it was last compacted.
async fn waits_for_an_hour(host: &Host, chat: &str) {
    common::eventually("the turn is recorded", Duration::from_secs(10), async || {
        conversation(&host.home, chat)["lastTurn"].as_u64().is_some_and(|at| u128::from(at) > minutes_ago(1))
    })
    .await;
    let (db, key) = record(&host.home, chat);
    let mut c = conversation(&host.home, chat);
    (c["used"], c["turnsSince"], c["lastTurn"]) = (json!(150_000), json!(9), json!(minutes_ago(60)));
    db.execute("UPDATE kv SET v = ?2 WHERE k = ?1", [key, c.to_string()]).expect("the record is moved back");
}

/// Waits until the bot's waiting agent runs its first compaction, and returns what it was asked.
async fn asked_to_compact(host: &Host, bot: &str) -> String {
    common::eventually("the agent was asked to compact", Duration::from_secs(30), async || compactions(host, bot) == 1)
        .await;
    host.prompts(bot).into_iter().find(|p| p.starts_with("/compact")).expect("asked just now")
}

/// The agent that was compacted beside its work is still the one that started it, in the session it opened, and was
/// compacted once.
fn never_stopped(host: &Host, bot: &str) {
    let asked = |method: &str| host.requests(bot, method).len();
    assert_eq!((asked("initialize"), asked("session/new"), asked("session/load")), (1, 1, 0));
    assert_eq!(compactions(host, bot), 1);
}

/// A chat that only waits for work its agent left running (a workflow, a command, a subagent) is compacted beside it,
/// once a wait: the agent isn't stopped, and what ends later still wakes the chat, in the compacted session.
#[tokio::test]
async fn a_chat_that_waits_for_its_work_is_compacted_beside_it_once_a_wait() {
    let host = host_with_its_clock().await;
    let bot = waiting_bot(&host).await;
    host.reply(&bot, "WAIT for them").await;
    waits_for_an_hour(&host, &bot).await;
    let asked = asked_to_compact(&host, &bot).await;
    assert!(asked.contains("Keep each job still running in the background: its id, what it is for"), "{asked}");
    assert_eq!(common::bot(&host.snapshot().await, &bot)["activity"], "Summarizing the earlier conversation…");
    let sent = host.call("send", json!({"botId": bot, "text": "how far are they?"})).await;
    assert_eq!(sent["entry"]["data"]["status"], "queued", "a message waits for the summary");
    tell_waiting(&host, &bot, "compacted");
    let line = notice(&host, &bot, "compaction").await;
    assert_eq!(line["data"]["compaction"]["byHost"], true);
    says(&host, &bot, "Heard.").await;

    tell_waiting(&host, &bot, "end-tests");
    says(&host, &bot, "Ended after 1 compactions: tests.").await;
    tell_waiting(&host, &bot, "end-review");
    says(&host, &bot, "Ended after 1 compactions: review.").await;
    never_stopped(&host, &bot);
}

/// So is a thread, by its bot's time and size, and its task goes on: work that ends during the compaction is answered
/// after it, in the compacted session, and that answer is the task's report.
#[tokio::test]
async fn a_thread_that_waits_for_its_work_is_compacted_beside_it_and_then_reports() {
    let host = host_with_its_clock().await;
    let bot = waiting_bot(&host).await;
    host.call("startThread", json!({"botId": bot, "text": "WAIT for them"})).await;
    let task = async || common::bot(&host.snapshot().await, &bot)["work"][0].clone();
    common::eventually("its task waits for the work", Duration::from_secs(30), async || {
        let task = task().await;
        task["phase"] == "background" && task["background"].as_array().is_some_and(|work| work.len() == 3)
    })
    .await;
    let thread = task().await["thread"].as_str().expect("a working task's thread").to_owned();
    waits_for_an_hour(&host, &thread).await;
    asked_to_compact(&host, &bot).await;
    for work in ["review", "tests", "search"] {
        tell_waiting(&host, &bot, &format!("end-{work}"));
    }
    common::eventually("the work ended", Duration::from_secs(10), async || task().await["background"].is_null()).await;
    let waits = task().await;
    assert_eq!(
        (&waits["status"], &waits["activity"]),
        (&json!("working"), &json!("Summarizing the earlier conversation…"))
    );

    tell_waiting(&host, &bot, "compacted");
    common::eventually("the task is done", Duration::from_secs(30), async || task().await["status"] == "done").await;
    let report = task().await["result"].clone();
    assert!(
        report.as_str().is_some_and(|r| r.contains("Ended after 1 compactions: review, tests, search.")),
        "{report}"
    );
    let read = host.call("threadEntries", json!({"botId": bot, "threadId": thread})).await;
    let told = read["entries"].as_array().expect("entries is a list");
    assert!(told.iter().any(|e| e["data"]["compaction"]["byHost"] == true), "the thread says so: {read}");
    never_stopped(&host, &bot);
}

/// How often `chat` (a bot's own or a thread's) says that it was summarized.
async fn summarized(host: &Host, chat: &str) -> usize {
    common::steer::entries(host, chat).await.iter().filter(|e| e["data"]["compaction"].is_object()).count()
}

/// What the bot's agent answered, oldest first.
async fn answers(host: &Host, bot: &str) -> Vec<Value> {
    let entries = common::steer::entries(host, bot).await;
    let answers = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
    answers.map(|e| e["data"]["text"].clone()).collect()
}

/// A bot of Kimi Code's, which answers `/compact` before it has compacted (docs/upstream-agents/kimi-code.md).
async fn kimi_bot(host: &Host) -> String {
    bot_of(host, "kimi", "kimi_agent.py", "").await
}

/// The bot's chat passes the size its user wants it compacted at. Its agent is asked for that right after the answer.
async fn fills_up(host: &Host, bot: &str) {
    host.reply(bot, "USAGE 10000").await;
    offered(host, bot).await;
    host.call("updateBot", json!({"id": bot, "compaction": "early"})).await;
    host.call("send", json!({"botId": bot, "text": "USAGE 210000"})).await;
}

/// Kimi was asked to compact the bot's chat: the chat reads that it is being summarized, a message waits, and nothing
/// says that it was before it was. Then the chat says so, once, and the message is answered in the compacted session, in
/// an agent started again once.
async fn goes_on_once_kimi_has_compacted(host: &Host, bot: &str) {
    asked_to_compact(host, bot).await;
    assert_eq!(common::bot(&host.snapshot().await, bot)["activity"], "Summarizing the earlier conversation…");
    let sent = host.call("send", json!({"botId": bot, "text": "where were we?"})).await;
    assert_eq!(sent["entry"]["data"]["status"], "queued", "a message waits for the summary");
    assert_eq!(summarized(host, bot).await, 0, "it wasn't yet");
    tell_waiting(host, bot, "compacted");
    says(host, bot, "Heard after 1 compactions.").await;
    assert_eq!((summarized(host, bot).await, compactions(host, bot)), (1, 1));
    assert_eq!(host.requests(bot, "session/load").len(), 1, "started again once");
}

#[tokio::test]
async fn an_idle_chat_goes_on_once_kimi_has_compacted_it() {
    let host = host_with_its_clock().await;
    let bot = kimi_bot(&host).await;
    host.call("updateBot", json!({"id": bot, "idleCompactionAfter": 30, "idleCompactionSize": 100_000})).await;
    left_alone(&host, &bot, 150_000, 60).await;
    goes_on_once_kimi_has_compacted(&host, &bot).await;
}

#[tokio::test]
async fn a_full_chat_goes_on_once_kimi_has_compacted_it() {
    let host = Host::start().await;
    let bot = kimi_bot(&host).await;
    fills_up(&host, &bot).await;
    goes_on_once_kimi_has_compacted(&host, &bot).await;
}

#[tokio::test]
async fn a_chat_its_user_compacts_goes_on_once_kimi_has() {
    let host = Host::start().await;
    let bot = kimi_bot(&host).await;
    host.reply(&bot, "hello").await;
    host.call("send", json!({"botId": bot, "text": "/compact"})).await;
    goes_on_once_kimi_has_compacted(&host, &bot).await;
}

/// So does a thread: its turn, which would end its session with it, isn't over before Kimi has compacted.
#[tokio::test]
async fn a_thread_its_user_compacts_goes_on_once_kimi_has() {
    let host = Host::start().await;
    let bot = kimi_bot(&host).await;
    let task = host.call("startThread", json!({"botId": bot, "text": "hello"})).await["taskId"].clone();
    let work = async || common::bot(&host.snapshot().await, &bot)["work"][0].clone();
    common::eventually("the thread answered", Duration::from_secs(30), async || work().await["status"] == "done").await;
    let write = async |text: &str| host.call("send", json!({"botId": bot, "taskId": task, "text": text})).await;
    write("/compact").await;
    asked_to_compact(&host, &bot).await;
    write("where were we?").await;
    tell_waiting(&host, &bot, "compacted");

    let thread = work().await["thread"].as_str().expect("the task's thread").to_owned();
    says(&host, &thread, "Heard after 1 compactions.").await;
    assert_eq!(summarized(&host, &thread).await, 1);
}

/// One that Kimi fails leaves the chat as it was, and what waited goes out in it. Nothing says that it was summarized;
/// its user hears why theirs wasn't, and nothing of one they didn't ask for.
#[tokio::test]
async fn a_compaction_kimi_fails_is_not_told_as_done() {
    let host = Host::start().await;
    let bot = kimi_bot(&host).await;
    fills_up(&host, &bot).await;
    asked_to_compact(&host, &bot).await;
    host.call("send", json!({"botId": bot, "text": "USAGE 10000 where were we?"})).await;
    tell_waiting(&host, &bot, "failed");
    let answered = async |count: usize| {
        common::eventually("the message is answered", Duration::from_secs(30), async || {
            answers(&host, &bot).await.len() == count
        })
        .await;
    };
    answered(3).await;
    let failed = async || {
        let entries = common::steer::entries(&host, &bot).await;
        let failed = |e: &&Value| e["data"]["text"].as_str().is_some_and(|text| text.contains("wasn't summarized"));
        entries.iter().filter(failed).map(|e| e["data"]["text"].clone()).collect::<Vec<_>>()
    };
    assert_eq!(failed().await, Vec::<Value>::new(), "no one asked for it");

    host.call("send", json!({"botId": bot, "text": "/compact"})).await;
    common::eventually("asked again", Duration::from_secs(30), async || compactions(&host, &bot) == 2).await;
    host.call("send", json!({"botId": bot, "text": "and now?"})).await;
    tell_waiting(&host, &bot, "failed");
    answered(4).await;
    assert_eq!(failed().await, ["The conversation wasn't summarized: APIConnectionError: fetch failed"]);
    assert_eq!(answers(&host, &bot).await, ["Heard after 0 compactions."; 4]);
    assert_eq!(summarized(&host, &bot).await, 0);
    assert_eq!(host.requests(&bot, "session/load").len(), 0, "never stopped");
}

/// Kimi takes no notice of a cancel while it compacts: Stop ends its process, well before the 15 seconds an agent has to
/// stop by itself, and the chat is as it was.
#[tokio::test]
async fn stop_ends_a_compaction_kimi_wont_cancel() {
    let host = Host::start().await;
    let bot = kimi_bot(&host).await;
    host.reply(&bot, "hello").await;
    host.call("send", json!({"botId": bot, "text": "/compact"})).await;
    common::eventually("Kimi compacts", Duration::from_secs(30), async || {
        host.workspace(&bot).join("compacting").exists()
    })
    .await;
    host.call("stop", json!({"botId": bot})).await;
    common::eventually("it stopped", Duration::from_secs(10), async || common::steer::idle(&host, &bot).await).await;
    host.reply(&bot, "where were we?").await;
    assert_eq!(answers(&host, &bot).await, ["Heard after 0 compactions."; 2]);
    assert_eq!(summarized(&host, &bot).await, 0);
}

/// An agent that ends the command before it has compacted and never says that it is done, as Kimi would in words Codync
/// doesn't know: nothing says that the chat was summarized, and the next message still gets through.
#[tokio::test]
async fn a_compaction_never_said_to_be_done_is_not_told_as_done() {
    let host = Host::start().await;
    let bot = bot_of(&host, "kimi", "busy_after_stop_agent.py", "").await;
    for text in ["hello", "/compact", "how far is it?"] {
        host.reply(&bot, text).await;
    }
    assert_eq!(summarized(&host, &bot).await, 0);
}

/// Kimi Code answers `/compact` before it has compacted and refuses every message until it has
/// (docs/upstream-agents/kimi-code.md), so its chat isn't compacted beside its work: the message its user comes back
/// with would be refused.
#[tokio::test]
async fn an_agent_that_answers_before_it_has_compacted_still_takes_the_message_its_user_comes_back_with() {
    let host = Host::start_with(&[("CODYNC_OWN_TURN_WAIT_SECS", OsStr::new("0"))]).await;
    let bot = bot_of(&host, "kimi", "busy_after_stop_agent.py", "").await;
    host.call("updateBot", json!({"id": bot, "idleCompactionAfter": 30, "idleCompactionSize": 100_000})).await;
    host.reply(&bot, "DETACH").await;
    waits_for_an_hour(&host, &bot).await;
    host.reply(&bot, "how far is it?").await;
}
