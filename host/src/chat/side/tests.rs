use super::*;
use crate::api::devices::Caller;
use crate::hub::{BotStatus, Hub};
use crate::store::Store;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
mod antigravity;

fn bot(cwd: &Path, id: &str) -> BotConfig {
    bot_with(cwd, id, "")
}

fn bot_with(cwd: &Path, id: &str, args: &str) -> BotConfig {
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
    serde_json::from_value(json!({
        "id": id, "name": "Tester", "backend": "fixture", "cwd": cwd,
        "command": format!("{} {args}", codync_agent::shell::python(&agent)), "notify": false,
    }))
    .expect("valid bot")
}

/// The side agent runs in the bot's folder, where the fixture logs every prompt it gets: only side questions' prompts
/// (the bot's own agent never got a turn).
fn only_side_prompts(cwd: &Path) -> bool {
    std::fs::read_to_string(cwd.join("prompts.jsonl"))
        .unwrap_or_default()
        .lines()
        .all(|line| line.contains("Conversation so far"))
}

/// A host with one fixture bot. `start()` is what lets the hub order entries; no bot turn is queued here.
fn hub(dir: &Path, cfg: &BotConfig) -> Arc<Hub> {
    let store = Store::open(&dir.join("test.db")).unwrap();
    store.save_bot(cfg).unwrap();
    let hub = Hub::new(
        store,
        "test-host".into(),
        crate::remote::identity::Identity::load_or_create(dir).unwrap(),
        "test-token".into(),
        19222,
    );
    hub.start().unwrap();
    hub
}

fn temp() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-side-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn entry(hub: &Hub, bot_id: &str, kind: EntryKind, text: &str) {
    let data = json!({"text": text, "side": kind == EntryKind::Notice});
    hub.add_entry(&Lane::main(bot_id), kind, 1, &data).unwrap();
}

/// The first side notice in `bot`'s chat, once one lands.
async fn side_notice(hub: &Hub, bot: &str) -> Entry {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let entries = hub.store.history(bot, i64::MAX, 100).unwrap();
            if let Some(e) = entries.into_iter().find(|e| e.kind == "notice" && e.data["side"] == true) {
                break e;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the side notice lands in the chat")
}

#[test]
fn parses_a_side_command_and_leaves_everything_else_alone() {
    assert_eq!(parse("/side what did we finish?"), Some("what did we finish?"));
    assert_eq!(parse("  /side   what changed?  "), Some("what changed?"));
    assert_eq!(parse("/side"), Some(""), "an empty question is still the command");
    assert_eq!(parse("/side    "), Some(""));
    assert_eq!(parse("/sidebar is a component"), None, "another slash command");
    assert_eq!(parse("/sideswipe"), None);
    assert_eq!(parse("what about /side?"), None, "only at the start");
    assert_eq!(parse("hello"), None);
}

#[tokio::test]
async fn a_snapshot_shows_recent_messages_and_skips_side_lines_and_steps() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    entry(&hub, "a", EntryKind::User, "start the release");
    entry(&hub, "a", EntryKind::Agent, "the build is green");
    entry(&hub, "a", EntryKind::Tool, "cargo test output");
    entry(&hub, "a", EntryKind::Notice, "a previous side answer");
    entry(&hub, "a", EntryKind::User, "and then?");

    let all = snapshot_of(&hub.store, "a", 24).unwrap();
    assert_eq!(all, "User: start the release\nTester: the build is green\nUser: and then?");
    let last = snapshot_of(&hub.store, "a", 2).unwrap();
    assert_eq!(last, "Tester: the build is green\nUser: and then?", "the limit takes the newest lines");
    assert_eq!(snapshot_of(&hub.store, "a", 24).unwrap(), all, "reading the snapshot changes nothing");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn an_empty_chat_asks_from_an_empty_snapshot() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    assert_eq!(snapshot_of(&hub.store, "a", 24).unwrap(), "");
    let p = prompt("", "what's done?", None);
    assert!(p.contains("No messages yet."));
    let question = |words: &str| Element::new(Tag::UserMessage).ours("Question:").data(words).to_string();
    assert!(p.ends_with(&question("what's done?")), "{p}");
    let p = prompt("", "why this one?", Some("we picked sqlite"));
    let quote = Element::new(Tag::ReplyingTo).ours("The question replies to this message:").data("we picked sqlite");
    assert!(p.ends_with(&format!("{quote}\n\n{}", question("why this one?"))), "{p}");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// `/side` never reaches the bot's actor: the bot stays idle, its own prompt log stays untouched, and the
/// throwaway agent's answer lands as a notice in the chat rather than as a turn in the bot's session.
#[tokio::test]
async fn a_side_question_runs_off_to_the_side_of_the_bot() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let sent = crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side what's done?"}))
        .await
        .unwrap();
    let e = hub.store.entry(sent["entry"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(e.data["status"], "sent", "a side question isn't queued behind a bot turn");
    assert_eq!(e.data["side"], true);

    let answer = side_notice(&hub, "a").await;
    let text = answer.data["text"].as_str().unwrap();
    assert!(text.contains("reply:"), "the throwaway agent answered: {text}");
    assert_eq!(hub.runtime("a").status, BotStatus::Idle, "the bot's actor never got a turn");
    assert!(only_side_prompts(&cwd), "nothing was sent to the bot's own session");
    let entries = hub.store.history("a", i64::MAX, 100).unwrap();
    assert_eq!(entries.iter().filter(|e| e.kind == "agent").count(), 0, "no agent turn in the main transcript");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn an_empty_side_question_and_a_group_get_a_notice_not_an_agent_turn() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let group: BotConfig = serde_json::from_value(json!({
        "id": "g", "name": "Crew", "kind": "group", "members": ["a"], "backend": "fixture", "cwd": cwd,
    }))
    .unwrap();
    hub.store.save_bot(&group).unwrap();

    for (bot_id, text, expected) in [("a", "/side", "Write a question"), ("g", "/side what's done?", "bot's own chat")]
    {
        let sent: Value =
            crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": bot_id, "text": text})).await.unwrap();
        assert_eq!(sent["entry"]["data"]["status"], "sent");
        let entries = hub.store.history(bot_id, i64::MAX, 100).unwrap();
        let notice = entries.iter().find(|e| e.kind == "notice" && e.data["side"] == true).unwrap();
        assert!(notice.data["text"].as_str().unwrap().contains(expected), "{}", notice.data["text"]);
    }
    assert_eq!(hub.runtime("a").status, BotStatus::Idle);
    assert!(!cwd.join("prompts.jsonl").exists(), "no agent got a prompt");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// Claude Code's side session keeps its own tools (its permission mode says which ask), but no MCP server: Codync's
/// tools stay out of reach, and Claude Code's own sandbox is off inside Codync's.
#[tokio::test]
async fn a_side_question_keeps_the_agents_tools_but_none_of_codyncs() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side TRY_TOOL send a message"}))
        .await
        .unwrap();

    let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
    assert!(answer.contains("tools: None"), "Claude Code's own tools aren't taken away: {answer}");
    assert!(answer.contains("servers: 0"), "no MCP server was offered: {answer}");
    assert!(answer.contains("attempted: refused"), "Codync's tools got nowhere: {answer}");
    let session: Value =
        serde_json::from_str(std::fs::read_to_string(cwd.join("sessions.jsonl")).unwrap().lines().last().unwrap())
            .unwrap();
    assert_eq!(session["params"]["cwd"], cwd.to_string_lossy().as_ref(), "it works in the bot's own folder");
    let options = &session["params"]["_meta"]["claudeCode"]["options"];
    assert_eq!(options["settings"]["sandbox"]["enabled"], false, "Claude Code's own sandbox is off: {options}");
    assert_eq!(options["persistSession"], false, "nothing is kept");
    let entries = hub.store.history("a", i64::MAX, 100).unwrap();
    assert_eq!(entries.iter().filter(|e| e.kind == "agent").count(), 0, "and nothing was said by the agent");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// A host with a fixture bot on another agent (`args`) in `mode`, asked a side question that makes its agent ask
/// permission for a tool.
async fn side_on(args: &str, mode: Option<&str>) -> (Arc<Hub>, PathBuf) {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut cfg = bot_with(&cwd, "a", args);
    cfg.mode = mode.map(str::to_owned);
    let hub = hub(&dir, &cfg);
    crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side TRY_TOOL what's done?"}))
        .await
        .unwrap();
    (hub, dir)
}

/// The side question's approval card, once it shows.
async fn side_card(hub: &Hub) -> Entry {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let entries = hub.store.history("a", i64::MAX, 100).unwrap();
            if let Some(e) = entries.into_iter().find(|e| e.kind == "permission" && e.data["side"] == true) {
                break e;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the side question's card shows")
}

async fn press(hub: &Arc<Hub>, card: &Entry, option: Option<&str>) -> Result<Value> {
    crate::api::dispatch(hub, &Caller::Local, "respondPermission", json!({"entryId": card.id, "optionId": option}))
        .await
}

/// What the side agent's mode asks about is an ordinary card in the chat that only the user answers: the agent hears
/// their pick, and the answer follows. The bot's own actor never sees the card.
#[tokio::test]
async fn a_side_agents_request_is_a_card_the_user_answers() {
    let (hub, dir) = side_on("--no-claude --modes", None).await;
    let card = side_card(&hub).await;
    assert_eq!(card.data["status"], "pending");
    assert_eq!(card.data["options"][0]["optionId"], "allow", "the agent's own options");
    assert_eq!(hub.bot_json(&hub.store.bot("a").unwrap().unwrap())["waiting"], 1, "the chat shows a card waits");
    press(&hub, &card, Some("allow")).await.unwrap();

    let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
    assert!(answer.contains("asked: allowed"), "the agent heard the user's pick: {answer}");
    let card = hub.store.entry(&card.id).unwrap();
    assert_eq!((card.data["status"].as_str(), card.data["selected"].as_str()), (Some("answered"), Some("allow")));
    assert_eq!(hub.runtime("a").status, BotStatus::Idle, "the bot's actor never got the card");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// A press marks the card at once, whatever the side question does next, and a second press on it (two devices, a
/// double tap, voice and a tap) changes nothing: the card stays answered with the first pick.
#[tokio::test]
async fn a_pressed_side_card_is_answered_at_once_and_a_second_press_changes_nothing() {
    let (hub, dir) = side_on("--no-claude --modes", None).await;
    let card = side_card(&hub).await;
    press(&hub, &card, Some("allow")).await.unwrap();
    let now = hub.store.entry(&card.id).unwrap();
    assert_eq!((now.data["status"].as_str(), now.data["selected"].as_str()), (Some("answered"), Some("allow")));
    press(&hub, &card, Some("allow")).await.expect("a second press is already submitted, not an error");
    let now = hub.store.entry(&card.id).unwrap();
    assert_eq!((now.data["status"].as_str(), now.data["selected"].as_str()), (Some("answered"), Some("allow")));

    let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
    assert!(answer.contains("asked: allowed"), "{answer}");
    assert_eq!(hub.store.entry(&card.id).unwrap().data["status"], "answered");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// A side agent that exits while its card waits ends the question: the card expires (it never reached the agent),
/// and a press after that changes nothing.
#[tokio::test]
async fn a_side_card_expires_when_its_agent_exits() {
    let (hub, dir) = side_on("--no-claude --modes --exit-asking", None).await;
    let card = side_card(&hub).await;
    let notice = side_notice(&hub, "a").await;
    assert!(notice.data["text"].as_str().unwrap().contains("failed"), "{}", notice.data["text"]);
    assert_eq!(hub.store.entry(&card.id).unwrap().data["status"], "expired");
    assert!(press(&hub, &card, Some("allow")).await.is_err(), "the question ended");
    assert_eq!(hub.store.entry(&card.id).unwrap().data["status"], "expired");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// Dismissing the card tells the agent `cancelled`, and the question still gets its answer.
#[tokio::test]
async fn a_dismissed_side_card_cancels_the_request() {
    let (hub, dir) = side_on("--no-claude --modes", None).await;
    let card = side_card(&hub).await;
    press(&hub, &card, None).await.unwrap();
    let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
    assert!(answer.contains("asked: refused"), "{answer}");
    assert_eq!(hub.store.entry(&card.id).unwrap().data["status"], "cancelled");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// An agent may ask before it hears the question too: before it switches to the bot's model (#1844).
#[tokio::test]
async fn what_a_side_agent_asks_before_the_question_is_a_card_too() {
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/switch_asking_agent.py");
    for (option, says) in [
        ("allow_once", "on big, 1 heard"),
        ("deny", "You turned down the switch to big, so the question wasn't answered."),
    ] {
        let dir = temp();
        let cwd = dir.join("a");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("asks"), "").unwrap();
        let command = Some(codync_agent::shell::python(&agent));
        let cfg = BotConfig { command, model: Some("big".into()), ..bot(&cwd, "a") };
        let hub = hub(&dir, &cfg);
        let ask = json!({"botId": "a", "text": "/side what's done?"});
        crate::api::dispatch(&hub, &Caller::Local, "send", ask).await.unwrap();
        let card = side_card(&hub).await;
        assert_eq!(card.data["title"], "Large context switch: big");
        press(&hub, &card, Some(option)).await.unwrap();
        let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
        assert!(answer.contains(says), "{option}: {answer}");
        hub.shutdown().await;
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// A card nobody answers expires after `cards::WAIT` and the side question stops, saying so; a late press finds no
/// question waiting and changes nothing. Codync never picks an option for it.
#[tokio::test]
async fn an_unanswered_side_card_expires_and_stops_the_question() {
    let (hub, dir) = side_on("--no-claude --modes", None).await;
    let card = side_card(&hub).await;
    let notice = side_notice(&hub, "a").await;
    let text = notice.data["text"].as_str().unwrap();
    assert!(text.contains("waited") && text.contains("no answer"), "{text}");
    assert!(!text.contains("asked:"), "the agent got no answer from Codync: {text}");
    let card_now = hub.store.entry(&card.id).unwrap();
    assert_eq!((card_now.data["status"].as_str(), card_now.data["selected"].as_str()), (Some("expired"), None));
    assert!(press(&hub, &card, Some("allow")).await.is_err(), "too late: the question ended");
    assert_eq!(hub.store.entry(&card.id).unwrap().data["status"], "expired");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// The side agent works in the bot's own permission mode: switched to it when it opens in another, left alone when
/// it opens in it, through a mode config option too.
#[tokio::test]
async fn a_side_agent_works_in_the_bots_own_mode() {
    for (args, mode, expected) in [
        ("--no-claude --modes", Some("plan"), "mode: plan switches: 1"),
        ("--no-claude --modes=config", Some("plan"), "mode: plan switches: 1"),
        ("--no-claude --modes", Some("auto"), "mode: auto switches: 0"),
        ("--no-claude --modes=plan", Some("plan"), "mode: plan switches: 0"),
    ] {
        let (hub, dir) = side_on(args, mode).await;
        let card = side_card(&hub).await;
        press(&hub, &card, Some("allow")).await.unwrap();
        let answer = side_notice(&hub, "a").await.data["text"].as_str().unwrap().to_owned();
        assert!(answer.contains(expected), "{args} in {mode:?}: {answer}");
        hub.shutdown().await;
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// Out of usage, the bot's next agent answers the side question, and a line above the answer says who did and why.
#[tokio::test]
async fn a_side_question_out_of_usage_moves_on_and_says_who_answered() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::write(cwd.join("own.limit"), "").unwrap();
    let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/relay_agent.py");
    let mut cfg = bot(&cwd, "a");
    let next = cfg.command.replace(format!("{} own", codync_agent::shell::python(&agent)));
    cfg.fallbacks = vec![crate::store::Fallback { backend: "fixture".into(), command: next, ..Default::default() }];
    let hub = hub(&dir, &cfg);
    let ask = json!({"botId": "a", "text": "/side what's done?"});
    crate::api::dispatch(&hub, &Caller::Local, "send", ask).await.unwrap();
    let notices = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let mut entries = hub.store.history("a", i64::MAX, 100).unwrap();
            entries.retain(|e| e.kind == "notice" && e.data["side"] == true);
            if entries.len() == 2 {
                break entries;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the line and the answer land in the chat");
    let text = |n: usize| notices[n].data["text"].as_str().unwrap();
    assert!(text(0).starts_with("Answered by ") && text(0).contains(": Usage limit"), "{}", text(0));
    assert!(text(1).contains("reply:"), "{}", text(1));
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// A question goes out though the bot's only agent rests, as a message would: the rest may be over before its time.
#[tokio::test]
async fn a_side_question_is_asked_though_every_agent_rests() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let (login, now) = (fallback::login::of(&cfg), crate::store::now_ms());
    fallback::rest::record(&hub.store, &login, Reason::OutOfCredits, now, None).expect("it rests");
    let ask = json!({"botId": "a", "text": "/side what's done?"});
    crate::api::dispatch(&hub, &Caller::Local, "send", ask).await.unwrap();
    let answer = side_notice(&hub, "a").await;
    assert!(answer.data["text"].as_str().unwrap().contains("reply:"), "{}", answer.data["text"]);
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_line_above_an_answer_tells_two_models_of_one_agent_apart() {
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": "a", "name": "A", "backend": "opencode", "model": "a/one",
        "fallbacks": [{"backend": "opencode", "model": "b/two"}],
    }))
    .unwrap();
    let left = Left { from: cfg.clone(), stopped: Some((Reason::ProviderAuth, None)) };
    let line = moved_line(
        &Store::open(Path::new(":memory:")).unwrap(),
        Jobs::side(&cfg, &Gateways::default()).chain(),
        &left,
        &fallback::effective(&cfg, 1),
    );
    assert_eq!(line, "Answered by OpenCode · b/two instead of OpenCode · a/one: Provider refused");
}

/// Where the OS sandbox can't hold the bot's agent, side questions don't run: the notice and `sideUnavailable` say
/// why, and no agent starts. (The unit tests' host never runs the sandbox; only the fixture agent stands in.)
#[tokio::test]
async fn without_a_sandbox_a_side_question_is_unavailable_and_says_why() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut cfg = bot(&cwd, "a");
    cfg.backend = "codex".into();
    let hub = hub(&dir, &cfg);
    let row = hub.store.bot("a").unwrap().unwrap();
    let why = hub.bot_json(&row)["sideUnavailable"].as_str().unwrap().to_owned();
    assert!(why.starts_with("Side questions run in the OS sandbox"), "{why}");
    crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side what's done?"}))
        .await
        .unwrap();
    assert_eq!(side_notice(&hub, "a").await.data["text"], why.as_str(), "the same words on every client");
    assert!(!cwd.join("prompts.jsonl").exists(), "no agent started");

    let fixture = hub.store.bot("a").map(|_| bot(&cwd, "b")).unwrap();
    hub.store.save_bot(&fixture).unwrap();
    let row = hub.store.bot("b").unwrap().unwrap();
    assert!(hub.bot_json(&row)["sideUnavailable"].is_null(), "absent where side questions run");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_snapshot_pages_past_a_tool_heavy_turn() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    entry(&hub, "a", EntryKind::User, "run the whole suite");
    for _ in 0..500 {
        entry(&hub, "a", EntryKind::Tool, "a test ran");
    }
    assert_eq!(snapshot_of(&hub.store, "a", 24).unwrap(), "User: run the whole suite", "steps never crowd it out");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn only_the_users_own_slash_side_is_a_command() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    let relayed =
        crate::chat::messages::save(&hub, &cfg, json!({"text": "/side note for later", "from": "host"})).unwrap();
    assert!(relayed.data["side"].is_null(), "what the host passes on reaches the bot as written");
    assert_eq!(relayed.data["status"], "queued");
    let typed = crate::chat::messages::save(&hub, &cfg, json!({"text": "/side what's left?"})).unwrap();
    assert_eq!(typed.data["side"], true);
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

/// A side question asked while the bot works, with a message queued behind it, joins the turn running now: the
/// queue, its turn and the running turn every client reads stay as they were.
#[tokio::test]
async fn a_side_question_during_a_turn_leaves_the_queue_and_the_running_turn() {
    let dir = temp();
    let cwd = dir.join("a");
    std::fs::create_dir_all(&cwd).unwrap();
    let cfg = bot(&cwd, "a");
    let hub = hub(&dir, &cfg);
    let main = Lane::main("a");
    hub.add_entry(&main, EntryKind::User, 5, &json!({"text": "run the suite", "status": "sent"})).unwrap();
    hub.add_entry(&main, EntryKind::Agent, 5, &json!({"text": "running it now", "final": false})).unwrap();
    let queued =
        hub.add_entry(&main, EntryKind::User, 6, &json!({"text": "then the docs", "status": "queued"})).unwrap();
    // A message the user took back while it waited: removed, so no client shows its turn.
    let gone = json!({"text": "never mind", "status": "cancelled", "removed": true});
    hub.add_entry(&main, EntryKind::User, 7, &gone).unwrap();

    let sent = crate::api::dispatch(&hub, &Caller::Local, "send", json!({"botId": "a", "text": "/side what's done?"}))
        .await
        .unwrap();
    assert_eq!(sent["entry"]["turn"], 5, "the question joins the running turn");
    assert_eq!(side_notice(&hub, "a").await.turn, 5, "and so does its answer");
    assert_eq!(hub.store.live_turn("a"), 5, "the running turn every client reads");
    let waiting = hub.store.queued_messages("a").unwrap();
    assert_eq!(
        waiting.iter().map(|e| (&e.id, e.turn)).collect::<Vec<_>>(),
        [(&queued.id, 6)],
        "the queue is untouched"
    );
    assert!(only_side_prompts(&cwd), "the bot's own agent got no turn");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_threads_slash_side_is_an_ordinary_message() {
    let dir = temp();
    let cfg = bot(&dir.join("a"), "a");
    let hub = hub(&dir, &cfg);
    let thread: BotConfig = serde_json::from_value(json!({
        "id": "thread-1", "name": "Tester", "backend": "fixture", "cwd": dir.join("a"), "threadOf": "a",
    }))
    .unwrap();
    let e = crate::chat::messages::save(&hub, &thread, json!({"text": "/side what's left?"})).unwrap();
    assert!(e.data["side"].is_null(), "a thread's words go to its agent as written");
    assert_eq!(e.data["status"], "queued");
    hub.shutdown().await;
    std::fs::remove_dir_all(&dir).ok();
}
