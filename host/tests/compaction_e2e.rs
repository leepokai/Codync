//! Compaction and rollover on a real host with disposable data: the host compacting a full conversation at the
//! end of a turn, its loop guard turning to a rollover, the handoff card the user edits or turns down, and a queued
//! compaction or a card the conversation no longer calls for.

use common::host::Host;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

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
    // The compaction leaves the instructions and the session as they are: the next message only names again the memory
    // that changed since the session opened, which the summary may have dropped.
    host.reply(&claude, "thanks").await;
    let prompts = host.prompts(&claude);
    let next = prompts.last().unwrap();
    assert!(next.contains("Memory updated: your MEMORY.md") && !next.contains("<bot_profile>"), "{next}");
    assert_eq!(host.requests(&claude, "session/load"), [] as [Value; 0]);

    let codex = early_bot(&host, "Codex-like", "codex").await;
    host.reply(&codex, "USAGE 150000 SIZE 200000").await;
    notice(&host, &codex, "compaction").await;
    assert!(host.prompts(&codex).iter().any(|p| p == "/compact"), "Codex's keep-list is in its config");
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

/// A usage reading can arrive after its turn's reply (a provider's late telemetry). A connected app hears the bot
/// again with it: no status or transcript change carries that bot event otherwise.
#[tokio::test]
async fn context_use_reported_outside_a_turn_reaches_clients() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Late", "instructions_agent.py", "silent").await;
    host.reply(&bot, "USAGE 10000 SIZE 200000").await;
    host.reply(&bot, "LATE_USAGE 120000 SIZE 200000 LATE_USAGE_FILE").await;

    let mut events = host.events().await;
    std::fs::write(host.workspace(&bot).join("fire_late_usage"), "").expect("release the late usage");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let event = tokio::time::timeout(Duration::from_millis(500), events.recv()).await.ok().flatten();
        if let Some(event) = event
            && event["type"] == "bot"
            && event["bot"]["id"] == bot
            && event["bot"]["context"] == json!({"used": 120_000, "size": 200_000})
        {
            return;
        }
        assert!(Instant::now() < deadline, "the late reading never reached the event stream");
    }
}

/// Grok's session status can omit the window: the session's model metadata supplies it, and the host records the
/// two as one context reading.
#[tokio::test]
async fn grok_session_status_uses_the_model_metadata_window() {
    let host = Host::start().await;
    let bot = host.fixture_bot_with_backend("Grok-like", "grok", "instructions_agent.py", "grok").await;
    host.reply(&bot, "GROK_CONTEXT 5020").await;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let shown = common::bot(&host.snapshot().await, &bot).clone();
        if shown["context"] == json!({"used": 5020, "size": 500_000}) {
            return;
        }
        assert!(Instant::now() < deadline, "the metadata window never reached the reading: {shown}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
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

/// Waits until the bot offers Summarize long chats, which an ACP agent gets once it reported its window.
async fn offered(host: &Host, bot: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while common::bot(&host.snapshot().await, bot)["compaction"].is_null() {
        assert!(Instant::now() < deadline, "the setting never showed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Any ACP agent that reports its context use gets the setting: one that lists a command for it (Qwen Code's
/// `/compress`) is compacted with that, one that lists none starts a new conversation from a handoff instead.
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
    let card = notice(&host, &plain, "handoff").await;
    assert_eq!(card["data"]["handoff"]["reason"], "long");
    assert!(!host.prompts(&plain).iter().any(|p| p.starts_with('/')), "nothing to compact with");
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
async fn a_size_restarts_claude_code_to_compact_there_itself() {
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

    host.call("updateBot", json!({"id": bot, "compaction": 300_000})).await;
    host.reply(&bot, "next").await;
    assert_eq!((window(), starts()), (json!(300_000), 2), "restarted before the turn, with the size");

    host.call("updateBot", json!({"id": bot, "compaction": "off"})).await;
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

/// A usage report can arrive just after the prompt's completion. It is still durable, and a rollover-only agent's
/// automatic handoff survives a host restart but is carried into only one fresh prompt.
#[tokio::test]
async fn late_usage_rolls_over_once_after_a_restart() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Late", "instructions_agent.py", "silent").await;
    host.reply(&bot, "LATE_USAGE 810000 SIZE 1000000").await;
    let card = notice(&host, &bot, "handoff").await;
    assert_eq!(card["data"]["handoff"]["status"], "sent");
    let text = card["data"]["handoff"]["text"].as_str().expect("the handoff text");
    assert!(
        text.contains("## Your last reply there\n\nok"),
        "the handoff carries the triggering turn's final reply: {text}"
    );
    assert_eq!(host.requests(&bot, "session/new").len(), 1, "the rollover waits for the next turn");

    host.restart(|_| {}).await;
    host.reply(&bot, "after the restart").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "the old conversation did not resume");
    let handoffs = host.prompts(&bot).iter().filter(|p| p.contains("<handoff>")).count();
    assert_eq!(handoffs, 1, "the durable handoff was accepted exactly once");
    let last = host.prompts(&bot).last().unwrap().clone();
    assert!(last.contains("<handoff>") && last.contains("after the restart"), "{last}");

    host.reply(&bot, "and again").await;
    assert_eq!(host.prompts(&bot).iter().filter(|p| p.contains("<handoff>")).count(), 1, "not carried twice");
}

/// A host can stop after the fresh session's prompt reached its agent but before that turn ended. Resuming it must
/// not write the handoff into that session a second time.
#[tokio::test]
async fn a_resumed_handoff_prompt_is_not_written_again() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Restart", "instructions_agent.py", "resumable").await;
    host.reply(&bot, "USAGE 810000 SIZE 1000000").await;
    notice(&host, &bot, "handoff").await;

    host.call("send", json!({"botId": bot, "text": "carry on HOLD"})).await;
    common::eventually("the handoff prompt reached the agent", Duration::from_secs(10), async || {
        host.prompts(&bot).len() == 2
    })
    .await;
    assert!(host.prompts(&bot)[1].contains("<handoff>"), "the fresh session received it");
    let before = host.call("history", json!({"botId": bot})).await;
    let finals = before["entries"].as_array().unwrap().iter().filter(|e| e["data"]["final"] == true).count();
    assert_eq!(finals, 1, "the handoff prompt must still be running when the host stops");

    host.crash();
    host.restart(|_| {}).await;
    common::eventually("the interrupted turn resumed", Duration::from_secs(30), async || host.prompts(&bot).len() == 3)
        .await;
    let prompts = host.prompts(&bot);
    assert!(!prompts[2].contains("<handoff>"), "the resume must not repeat it: {}", prompts[2]);
    assert_eq!(prompts.iter().filter(|p| p.contains("<handoff>")).count(), 1, "it was written exactly once");
    host.reply(&bot, "after the resume").await;
    let prompts = host.prompts(&bot);
    assert_eq!(prompts.len(), 4, "{prompts:?}");
    assert!(!prompts[3].contains("<handoff>"), "a settled handoff is not carried again: {}", prompts[3]);
}

/// A handoff prompt the agent took in but whose turn failed (rate limit) was written to that session: the next
/// prompt in the same session must not carry the recap again, and a successful turn there settles it. Only a
/// prompt that never got written is carried again (see `handoff::automatic_rejected`).
#[tokio::test]
async fn a_failed_handoff_prompt_is_not_carried_again_in_its_session() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Rejected", "instructions_agent.py", "resumable").await;
    host.reply(&bot, "USAGE 810000 SIZE 1000000").await;
    notice(&host, &bot, "handoff").await;

    host.call("send", json!({"botId": bot, "text": "carry on REJECT_ONCE"})).await;
    common::eventually("the handoff prompt reached the agent", Duration::from_secs(10), async || {
        host.prompts(&bot).len() == 2
    })
    .await;
    assert!(host.prompts(&bot)[1].contains("<handoff>"), "the fresh session received it");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !host.call("history", json!({"botId": bot})).await.to_string().contains("The agent failed") {
        assert!(Instant::now() < deadline, "the handoff prompt was never rejected");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    host.reply(&bot, "after the rejection").await;
    let prompts = host.prompts(&bot);
    assert_eq!(prompts.len(), 3, "{prompts:?}");
    assert!(
        !prompts[2].contains("<handoff>"),
        "the prompt reached the agent: the retry in its session must not repeat the recap: {}",
        prompts[2]
    );
    assert_eq!(prompts.iter().filter(|p| p.contains("<handoff>")).count(), 1, "carried once, settled by the retry");
    host.reply(&bot, "and again").await;
    let prompts = host.prompts(&bot);
    assert_eq!(prompts.len(), 4, "{prompts:?}");
    assert!(!prompts[3].contains("<handoff>"), "a settled handoff is not carried again: {}", prompts[3]);
}

/// The crash window of an automatic rollover is handoff recorded but old session not forgotten yet. On the next
/// turn the host must forget that session before composing, never carry the handoff backward into the full one.
#[tokio::test]
async fn a_restart_inside_the_rollover_write_still_starts_fresh() {
    let mut host = Host::start().await;
    let bot = host.fixture_bot("Crash", "instructions_agent.py", "resumable").await;
    host.reply(&bot, "LATE_USAGE 810000 SIZE 1000000").await;
    notice(&host, &bot, "handoff").await;

    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
    let stored: String = db
        .query_row("SELECT v FROM kv WHERE k = ?1", [format!("handoff.automatic.{bot}")], |row| row.get(0))
        .expect("the automatic handoff is durable");
    let kept: Value = serde_json::from_str(&stored).expect("the automatic handoff is json");
    let old = kept["session"].as_str().expect("the handoff names its session").to_owned();
    db.execute("UPDATE bots SET session_id = ?1 WHERE id = ?2", (old.as_str(), bot.as_str()))
        .expect("restore the crash window's old session");
    drop(db);

    host.restart(|_| {}).await;
    host.reply(&bot, "after the crash window").await;
    assert_eq!(host.requests(&bot, "session/load").len(), 0, "the full session was not resumed");
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "a fresh session replaced it");
    let last = host.prompts(&bot).last().unwrap().clone();
    assert!(last.contains("<handoff>") && last.contains("after the crash window"), "{last}");
    assert_eq!(
        host.prompts(&bot).iter().filter(|p| p.contains("<handoff>")).count(),
        1,
        "the handoff was accepted once"
    );
}

/// An idle rollover-only conversation must not stop at a draft nobody can review: once its cache is cold the host
/// sends its automatic handoff and the next turn starts fresh with it.
#[tokio::test]
async fn an_idle_rollover_only_conversation_rolls_over_automatically() {
    let host = Host::start_with(&[("CODYNC_IDLE_STOP_SECS", std::ffi::OsStr::new("1"))]).await;
    let bot = host.fixture_bot("Idle", "instructions_agent.py", "silent").await;
    host.reply(&bot, "USAGE 100000 SIZE 1000000").await;

    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
    let session: String = db
        .query_row("SELECT session_id FROM bots WHERE id = ?1", [bot.as_str()], |row| row.get(0))
        .expect("the bot's session");
    let key = format!("compaction.{bot}.{session}");
    let stored: String =
        db.query_row("SELECT v FROM kv WHERE k = ?1", [key.as_str()], |row| row.get(0)).expect("the conversation");
    let mut conversation: Value = serde_json::from_str(&stored).expect("the conversation is json");
    let now =
        i64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("time").as_millis())
            .expect("time");
    conversation["used"] = json!(810_000);
    conversation["lastTurn"] = json!(now - 6 * 60_000);
    db.execute("UPDATE kv SET v = ?1 WHERE k = ?2", (serde_json::to_string(&conversation).unwrap(), key.as_str()))
        .expect("age the conversation past its cache life");
    drop(db);

    let card = notice(&host, &bot, "handoff").await;
    assert_eq!(card["data"]["handoff"]["status"], "sent", "not a draft nobody can review");
    host.reply(&bot, "after the cold cache").await;
    assert_eq!(host.requests(&bot, "session/new").len(), 2, "the next turn started fresh");
    let last = host.prompts(&bot).last().unwrap().clone();
    assert!(last.contains("<handoff>") && last.contains("after the cold cache"), "{last}");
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

/// Runs one workflow agent step on `bot` whose prompt is `task`: the step's id.
async fn run_step(host: &Host, bot: &str, task: &str) -> String {
    let created = host.call("createWorkflow", json!({"title": "Step"})).await;
    let workflow = created["workflow"]["id"].as_str().expect("workflow id").to_owned();
    let graph = json!({
        "nodes": [{"id": "a", "kind": "agent", "at": {"x": 80, "y": 80}, "fields": {"botId": bot, "task": task}}],
        "edges": []
    });
    host.call("saveWorkflowGraph", json!({"id": workflow, "baseRevision": 1, "graph": graph})).await;
    host.call("runWorkflowStep", json!({"id": workflow, "nodeId": "a", "requestId": uuid::Uuid::new_v4().to_string()}))
        .await["step"]["id"]
        .as_str()
        .expect("step id")
        .to_owned()
}

/// Waits until workflow step `id` is no longer running.
async fn step_done(host: &Host, id: &str) {
    common::eventually("the workflow step ended", Duration::from_secs(30), async || {
        host.call("workflowStep", json!({"stepId": id})).await["step"]["status"] != "running"
    })
    .await;
}

/// An automatic rollover waits for the main chat's next turn. A workflow step of the same bot running first uses
/// its own per-run session and must neither take nor consume that handoff.
#[tokio::test]
async fn a_workflow_step_does_not_steal_the_main_chats_rollover_handoff() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Workflow", "instructions_agent.py", "silent").await;
    host.reply(&bot, "LATE_USAGE 810000 SIZE 1000000").await;
    notice(&host, &bot, "handoff").await;

    let step = run_step(&host, &bot, "workflow step").await;
    step_done(&host, &step).await;
    let prompts = host.prompts(&bot);
    let workflow = prompts.iter().find(|p| p.contains("workflow step")).expect("the workflow prompt");
    assert!(!workflow.contains("<handoff>"), "the workflow slot must not take the main chat's handoff: {workflow}");

    host.reply(&bot, "after the workflow").await;
    let prompts = host.prompts(&bot);
    let last = prompts.last().unwrap();
    assert!(last.contains("<handoff>") && last.contains("after the workflow"), "{last}");
    assert_eq!(prompts.iter().filter(|p| p.contains("<handoff>")).count(), 1, "the handoff was accepted once");
}

/// A usage report for the main session can arrive while the same bot is inside a workflow step. The main session is
/// still at a safe boundary, so its rollover is decided then; the workflow's own session is left alone.
#[tokio::test]
async fn late_usage_during_a_workflow_step_still_protects_the_main_chat() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Busy", "instructions_agent.py", "silent").await;
    host.reply(&bot, "LATE_USAGE 810000 SIZE 1000000 LATE_USAGE_FILE").await;

    let step = run_step(&host, &bot, "workflow HOLD").await;
    common::eventually("the workflow step is holding", Duration::from_secs(30), async || {
        host.prompts(&bot).iter().any(|p| p.contains("workflow HOLD"))
    })
    .await;
    std::fs::write(host.workspace(&bot).join("fire_late_usage"), "").expect("fire the late usage report");
    let card = notice(&host, &bot, "handoff").await;
    assert_eq!(card["data"]["handoff"]["status"], "sent");
    assert_eq!(host.call("workflowStep", json!({"stepId": step})).await["step"]["status"], "running");

    release(&host, &bot);
    step_done(&host, &step).await;
    host.reply(&bot, "after the held step").await;
    let last = host.prompts(&bot).last().unwrap().clone();
    assert!(last.contains("<handoff>") && last.contains("after the held step"), "{last}");
}

/// A member compacting itself during a room turn is the member's own conversation maintenance, not a message in
/// the room. The notice belongs in the member's group chat lane, never in the room's transcript.
#[tokio::test]
async fn a_group_members_compaction_notice_stays_out_of_the_room() {
    let host = Host::start().await;
    let member = host.fixture_bot("Member", "instructions_agent.py", "reporting").await;
    let group =
        host.call("createBot", json!({"name": "Room", "kind": "group", "members": [member]})).await["bot"]["id"]
            .as_str()
            .expect("group id")
            .to_owned();
    host.call("send", json!({"botId": group, "text": "COMPACT_NOW then answer"})).await;
    common::eventually("the member answered in the room", Duration::from_secs(30), async || {
        common::steer::entries(&host, &group).await.iter().any(|e| e["kind"] == "agent" && e["data"]["final"] == true)
    })
    .await;

    let room = common::steer::entries(&host, &group).await;
    assert!(
        !room.iter().any(|e| e["data"]["compaction"].is_object()),
        "the room must not get the maintenance notice: {room:?}"
    );
    let chat = format!("groupchat-{group}.{member}");
    common::eventually("the member's own lane has the notice", Duration::from_secs(10), async || {
        common::steer::entries(&host, &chat).await.iter().any(|e| e["data"]["compaction"].is_object())
    })
    .await;
}

/// A member's long-lived group chat is a conversation of its own: once its agent reports the window there, the
/// user's threshold applies to it too. Before that, the window was recorded only for the member's main chat.
#[tokio::test]
async fn a_group_reply_thread_follows_the_chosen_threshold() {
    let host = Host::start().await;
    let member = host.fixture_bot("Member", "instructions_agent.py", "listing").await;
    host.call("updateBot", json!({"id": member, "compaction": "early"})).await;
    let group =
        host.call("createBot", json!({"name": "Room", "kind": "group", "members": [member]})).await["bot"]["id"]
            .as_str()
            .expect("group id")
            .to_owned();
    host.call("send", json!({"botId": group, "text": "USAGE 210000 SIZE 1000000"})).await;
    common::eventually("the group chat compacts", Duration::from_secs(30), async || {
        host.prompts(&member).iter().any(|p| p == "/compress")
    })
    .await;
}

/// Routine runs are per-run slots: even when one reports a full window, the host records the telemetry but must not
/// compact or roll over the run's session as if it were a long-lived work thread.
#[tokio::test]
async fn a_routine_run_reporting_a_full_context_is_not_rolled_over() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Routine", "routine_agent.py", "").await;
    let routine = host
        .call(
            "saveRoutine",
            json!({"botId": bot, "name": "Full", "instruction": "USAGE 950000 SIZE 1000000",
                "triggers": [{"type": "webhook"}], "timeoutSeconds": 30}),
        )
        .await["routine"]["id"]
        .as_str()
        .expect("routine id")
        .to_owned();
    let run = host.call("runRoutine", json!({"botId": bot, "id": routine})).await;
    let run_id = run["run"]["id"].as_str().expect("run id").to_owned();
    common::eventually("the routine run finished", Duration::from_secs(30), async || {
        host.call("routines", json!({"botId": bot})).await["runs"]
            .as_array()
            .is_some_and(|runs| runs.iter().any(|r| r["id"] == run_id && r["status"] == "succeeded"))
    })
    .await;

    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
    let mut keys = db.prepare("SELECT k FROM kv WHERE k LIKE 'handoff.automatic.%'").expect("query handoffs");
    let left: Vec<String> = keys.query_map([], |row| row.get(0)).expect("read handoffs").flatten().collect();
    assert!(left.is_empty(), "a routine slot must not leave a rollover handoff: {left:?}");
}

/// A workflow step's usage report can arrive after the step finished and its session bookkeeping was deleted. The
/// session is still a per-run slot, so recording that report must not turn it into a work-thread rollover.
#[tokio::test]
async fn late_usage_after_a_workflow_step_is_not_rolled_over() {
    let host = Host::start().await;
    let bot = host.fixture_bot("Late step", "instructions_agent.py", "silent").await;
    let step = run_step(&host, &bot, "workflow LATE_USAGE 950000 SIZE 1000000 LATE_USAGE_FILE").await;
    step_done(&host, &step).await;
    let key = format!("lane.session.{bot}@{bot}/workflow-{step}");
    common::eventually("the step's session row is gone", Duration::from_secs(10), async || {
        let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
        db.query_row("SELECT COUNT(*) FROM kv WHERE k = ?1", [key.as_str()], |row| row.get::<_, i64>(0)).unwrap_or(0)
            == 0
    })
    .await;

    std::fs::write(host.workspace(&bot).join("fire_late_usage"), "").expect("fire the late usage report");
    common::eventually("the late usage was recorded", Duration::from_secs(10), async || {
        let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
        db.query_row("SELECT COUNT(*) FROM kv WHERE k GLOB 'compaction.*' AND v LIKE '%\"used\":950000%'", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap_or(0)
            > 0
    })
    .await;

    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the host's store");
    let handoffs: i64 = db
        .query_row("SELECT COUNT(*) FROM kv WHERE k GLOB 'handoff.automatic.*'", [], |row| row.get(0))
        .expect("count handoffs");
    assert_eq!(handoffs, 0, "the workflow slot must not roll over after its run");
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
