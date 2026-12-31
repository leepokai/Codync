use super::*;
use crate::prompt::{Element, NoteKind, Tag};
use codync_network::Access;
use serde_json::json;
use std::sync::Arc;

/// `text` as the fake agents log a prompt holding it (a JSON string), for looking it up in `prompts.jsonl`.
fn logged(text: &str) -> String {
    let json = serde_json::to_string(text).expect("a string");
    json[1..json.len() - 1].to_owned()
}

/// How a room line by `from` that says `text` is logged, past its id.
fn room_line(from: &str, text: &str) -> String {
    logged(&format!("from=\"{from}\">\n{text}"))
}

fn bot(id: &str, name: &str) -> BotConfig {
    serde_json::from_value(json!({"id": id, "name": name, "backend": "claude", "cwd": "/nowhere"})).expect("valid bot")
}

fn said(text: &str) -> Entry {
    Entry {
        id: "e".into(),
        seq: 1,
        bot_id: "g".into(),
        rev: 1,
        kind: "user".into(),
        turn: 1,
        data: json!({"text": text}),
        created_at: 0,
        updated_at: 0,
    }
}

use crate::api::devices::Caller;
use crate::hub::BotStatus;
use std::path::PathBuf;
use std::time::Duration;

/// How long a step may take before the test calls it stuck. Generous: fixture agents start as
/// real processes, and a busy CI runner (Windows above all) can take seconds to start one.
const WAIT: Duration = Duration::from_secs(30);

/// A host with agent bots (the scripted fixture agent) and a group of them all.
struct Room {
    hub: Arc<Hub>,
    dir: PathBuf,
    group: String,
}

impl Room {
    /// Bots `a` and `b`.
    fn new() -> Self {
        Self::with(&["a", "b"])
    }

    fn with(ids: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("codync-group-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let agent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/team_agent.py");
        for &id in ids {
            let cwd = dir.join(id);
            std::fs::create_dir_all(&cwd).unwrap();
            let cfg: BotConfig = serde_json::from_value(json!({
                "id": id, "name": id, "backend": "fixture", "cwd": cwd,
                "command": codync_agent::shell::python(&agent), "notify": false,
            }))
            .unwrap();
            store.save_bot(&cfg).unwrap();
        }
        let hub = Hub::new(
            store,
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(&dir).unwrap(),
            "test-token".into(),
            19222,
        );
        hub.start().unwrap();
        // `a` twice: the roster deduplicates.
        let members = [ids, &["a"]].concat();
        let group = hub
            .create_bot(
                serde_json::from_value(
                    json!({"id": "", "kind": "group", "name": "Crew", "description": "Ship the release", "members": members}),
                )
                .unwrap(),
            )
            .unwrap();
        let group = group["id"].as_str().unwrap().to_owned();
        Self { hub, dir, group }
    }

    async fn send(&self, text: &str, reply_to: Option<&str>) -> Entry {
        let sent = crate::api::dispatch(
            &self.hub,
            &Caller::Local,
            "send",
            json!({"botId": self.group, "text": text, "replyTo": reply_to}),
        )
        .await
        .unwrap();
        serde_json::from_value::<serde_json::Value>(sent["entry"].clone())
            .ok()
            .and_then(|e| self.hub.store.entry(e["id"].as_str()?))
            .unwrap()
    }

    fn replies(&self, lane: &Lane) -> Vec<(String, String)> {
        self.hub
            .store
            .messages_after(lane, 0, 100)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "agent")
            .map(|e| (e.data["author"].as_str().unwrap().to_owned(), e.data["text"].as_str().unwrap().to_owned()))
            .collect()
    }

    async fn until(&self, done: impl Fn() -> bool, what: &str) {
        tokio::time::timeout(WAIT, async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect(what);
    }

    async fn settle(&self) {
        let members = chats::group(&self.hub.store, &self.group).unwrap().members;
        let ids: Vec<_> = members.iter().map(|b| [b.clone(), self.thread(b)]).collect();
        tokio::time::timeout(WAIT, async {
            loop {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let idle = ids.iter().flatten().all(|b| self.hub.runtime(b).status == BotStatus::Idle);
                if idle && self.hub.store.open_round(&self.group).unwrap().is_none() {
                    break;
                }
            }
        })
        .await
        .unwrap_or_else(|_| {
            let rts: Vec<_> = ids.iter().flatten().map(|b| (b.clone(), self.hub.runtime(b).status)).collect();
            let bots: Vec<_> =
                self.hub.bots_json(0).unwrap().iter().map(|b| (b["id"].clone(), b["status"].clone())).collect();
            panic!("room settles: {rts:?} {bots:?}")
        });
    }

    /// What `member` says on the prompts that have these words.
    fn script(&self, member: &str, rules: &[(&str, &str)]) {
        let rules: Vec<_> = rules.iter().map(|(when, say)| json!({"when": when, "say": say})).collect();
        std::fs::write(self.dir.join(member).join("script.json"), json!(rules).to_string()).unwrap();
    }

    /// The prompts `member` got, oldest first.
    fn prompts(&self, member: &str) -> Vec<String> {
        let log = std::fs::read_to_string(self.dir.join(member).join("prompts.jsonl")).unwrap_or_default();
        log.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// Who said what in the group, once everybody is done.
    async fn said(&self) -> Vec<(String, String)> {
        self.settle().await;
        self.replies(&Lane::main(&self.group))
    }

    /// `member`'s group chat in the group.
    fn thread(&self, member: &str) -> String {
        chats::id(&self.group, member)
    }

    async fn shutdown(self) {
        self.hub.shutdown().await;
        let _ = std::fs::remove_dir_all(self.dir);
    }
}

#[tokio::test]
async fn a_skill_command_reaches_the_members_that_have_the_skill_on() {
    let room = Room::new();
    let pdf = json!([{"id": "pdf", "name": "PDF", "description": "", "source": "custom"}]);
    room.hub.store.kv_set("skills", &pdf.to_string()).unwrap();
    let mut a = room.hub.store.bot("a").unwrap().unwrap().config;
    a.skills = vec!["pdf".into()];
    room.hub.store.save_bot(&a).unwrap();
    let group = room.hub.store.bot(&room.group).unwrap().unwrap().config;
    assert_eq!(members_skills(&room.hub, &group), ["pdf"], "the skills the room's messages can ask for");

    room.send("/pdf merge these @all", None).await;
    room.settle().await;
    let prompts = |id: &str| std::fs::read_to_string(room.dir.join(id).join("prompts.jsonl")).unwrap();
    let picked = room_line("user", &format!("{}\nThe user picked the \"PDF\" skill", NoteKind::Skill.open()));
    assert!(prompts("a").contains(&picked), "{}", prompts("a"));
    assert!(
        prompts("b").contains(&room_line("user", "/pdf merge these @all")),
        "a member without it reads what was typed: {}",
        prompts("b")
    );
    room.shutdown().await;
}

/// The user's reply to a held message holds whoever reads it, as anything else read on a page does: an agent with no
/// mode careful enough doesn't get its words, and the group says so.
#[tokio::test]
async fn a_reply_to_a_held_message_holds_whoever_reads_it() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    let held = json!({"text": "HELD words", "final": true, "author": "b", "level": "ask"});
    let held = room.hub.add_entry(&main, EntryKind::Agent, 1, &held).expect("added");
    room.send("@a about that", Some(&held.id)).await;
    room.settle().await;
    let notices = room.hub.store.entries_since(0, 100).unwrap();
    let failed = |id: &str| notices.iter().any(|e| e.data["author"] == id && e.data["stopReason"] == "start_failed");
    for id in ["a", "b"] {
        assert!(failed(id) && !room.dir.join(id).join("prompts.jsonl").exists(), "{id}: {notices:?}");
    }
    room.shutdown().await;
}

/// A room turn reads a held turn's words only as strictly held; a conversation's side session reads them all, since its
/// conversation holds it.
#[tokio::test]
async fn a_rooms_held_words_wait_for_a_turn_held_as_strictly() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    let add = |data: serde_json::Value| room.hub.add_entry(&main, EntryKind::Agent, 1, &data).expect("added");
    let held = add(json!({"text": "held here", "final": true, "author": "b", "level": "ask"}));
    assert!(!covers(Some(Hold::FREE), &held));
    assert!(covers(Some(Hold::message(Access::Ask)), &held));
    assert!(covers(None, &held), "a side session");
    room.shutdown().await;
}

#[tokio::test]
async fn replies_quote_the_message_they_answer() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    room.send("@a start here", None).await;
    room.settle().await;
    let answer = room.hub.store.messages_after(&main, 0, 100).unwrap();
    let answer = answer.iter().find(|e| e.kind == "agent" && e.data["final"] == true).unwrap();
    let reply = room.send("@a about that", Some(&answer.id)).await;
    assert_eq!(reply.data["replyTo"], json!({"id": answer.id, "author": "a", "text": "reply: group"}));
    room.settle().await;
    let prompts = |id: &str| std::fs::read_to_string(room.dir.join(id).join("prompts.jsonl")).unwrap();
    let replying = Element::new(Tag::ReplyingTo).data("This replies to your message:").data("reply: group");
    assert!(
        prompts("a").contains(&room_line("user", &format!("{replying}\n@a about that"))),
        "the room line carries the quote: {}",
        prompts("a")
    );
    let send = |b: serde_json::Value| crate::api::dispatch(&room.hub, &Caller::Local, "send", b);
    assert!(send(json!({"botId": "a", "text": "x", "replyTo": answer.id})).await.is_err(), "another chat's message");

    // Sending read the chat; only the answer to the reply is new.
    let unread = || room.hub.bot_value_for_test(&room.group)["unread"].as_i64().unwrap();
    assert_eq!(unread(), 1);
    crate::api::dispatch(&room.hub, &Caller::Local, "markRead", json!({"botId": room.group})).await.unwrap();
    assert_eq!(unread(), 0);

    // Reactions toggle, and reacting to a read message doesn't make it unread.
    let react = |emoji: &str| {
        crate::api::dispatch(&room.hub, &Caller::Local, "react", json!({"entryId": answer.id, "emoji": emoji}))
    };
    react("👍").await.unwrap();
    let reacted = react("✅").await.unwrap();
    assert_eq!(reacted["entry"]["data"]["reactions"], json!(["👍", "✅"]));
    assert_eq!(unread(), 0);
    let undone = react("👍").await.unwrap();
    assert_eq!(undone["entry"]["data"]["reactions"], json!(["✅"]));
    assert!(react("hi").await.is_err(), "only emoji");

    // In a bot's own chat the agent reads the quote before the text.
    let dm = send(json!({"botId": "b", "text": "main"})).await.unwrap();
    room.settle().await;
    send(json!({"botId": "b", "text": "aside", "replyTo": dm["entry"]["id"]})).await.unwrap();
    room.settle().await;
    assert!(
        prompts("b").lines().last().unwrap().contains(&logged(&format!(
            "{}\n\naside",
            Element::new(Tag::ReplyingTo).data("This replies to the user's earlier message:").data("main")
        ))),
        "{}",
        prompts("b")
    );
    room.shutdown().await;
}

/// `a` answers the room from its group chat there: its own chat's turn doesn't hold the room up.
#[tokio::test]
async fn a_member_busy_in_its_own_chat_answers_the_room_at_once() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    // The room's prompt tells the chat too: the fixture never reads a command in it.
    let hold = json!({"botId": "a", "text": format!("{} BLOCK", "long work ".repeat(40))});
    crate::api::dispatch(&room.hub, &Caller::Local, "send", hold).await.unwrap();
    room.until(|| room.hub.runtime("a").status == BotStatus::Working, "a starts its own turn").await;
    room.send("@a are you there", None).await;
    room.until(|| !room.replies(&main).is_empty(), "a answers the room while its own turn runs").await;
    assert_eq!(room.replies(&main), [("a".to_owned(), "reply: group".to_owned())]);
    assert_eq!(room.hub.runtime("a").status, BotStatus::Working, "its own turn still runs");
    let notices = room.hub.store.history(&room.group, i64::MAX, 100).unwrap();
    assert!(notices.iter().all(|e| e.kind != "notice"), "nothing says it is busy");
    // Its group chat isn't the box's: it takes no seat under maxThreads and the dispatcher leaves it alone.
    let thread = room.thread("a");
    assert!(room.hub.store.bot(&thread).unwrap().is_some_and(|r| r.config.is_group_chat()));
    assert!(crate::chat::work::of(&room.hub.store, "a").is_empty());
    std::fs::write(room.dir.join("a/release"), "").unwrap();
    room.settle().await;
    room.shutdown().await;
}

/// A room turn that runs long doesn't hold up the member's own chat, and Stop there leaves the room alone; the
/// group's Stop ends it.
#[tokio::test]
async fn the_room_and_a_members_own_chat_never_wait_on_each_other() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    room.send("@a BLOCK hold the room", None).await;
    let thread = room.thread("a");
    room.until(|| room.hub.runtime(&thread).status == BotStatus::Working, "a answers the room").await;
    let send = |text: &str| {
        crate::api::dispatch(&room.hub, &Caller::Local, "send", json!({"botId": "a", "text": text.to_owned()}))
    };
    send("hello").await.unwrap();
    let own = || room.replies(&Lane::main("a"));
    room.until(|| !own().is_empty(), "a's own chat answers meanwhile").await;
    crate::api::dispatch(&room.hub, &Caller::Local, "stop", json!({"botId": "a"})).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(room.hub.runtime(&thread).status, BotStatus::Working, "Stop in its own chat leaves the room turn");
    crate::api::dispatch(&room.hub, &Caller::Local, "stop", json!({"botId": room.group})).await.unwrap();
    room.until(|| room.hub.runtime(&thread).status != BotStatus::Working, "the group's Stop ends it").await;
    assert_eq!(room.replies(&main), [] as [(String, String); 0]);
    room.shutdown().await;
}

/// A card in a group waits on the group chat of the member that raised it; a thread's on that thread.
#[test]
fn a_card_in_a_group_is_answered_by_its_members_group_chat() {
    let card = |author: &str, thread: Option<&str>| Entry {
        bot_id: "g".into(),
        kind: "permission".into(),
        data: json!({"author": author, "thread": thread.map(|id| json!({"id": id}))}),
        ..said("")
    };
    assert_eq!(crate::chat::work::card_actor(&card("a", None)), chats::id("g", "a"));
    assert_eq!(crate::chat::work::card_actor(&card("g", None)), "g", "the chat's own");
    assert_eq!(crate::chat::work::card_actor(&card("a", Some("thread-1"))), "thread-1");
}

#[test]
fn pass_is_recognized_loosely() {
    for t in ["(pass)", " (pass) ", "\"(pass)\"", "pass.", ""] {
        assert!(is_pass(t), "{t:?}");
    }
    assert!(!is_pass("I'll pass this to Bob"));
}

#[test]
fn a_routine_that_ends_in_a_pass_says_nothing() {
    for t in [
        "(pass)",
        "Product newsletter, doesn't qualify. (pass)",
        "**Nothing new in the inbox.**\n\n(pass)",
        "All quiet.\n  (pass)  \n",
        "Shipped.\n(pass).",
        "**(pass)**",
        "產品電子報，不符合條件。(pass)",
        "沒有新郵件。(pass)。",
        "",
    ] {
        assert!(ends_in_pass(t), "{t:?}");
    }
    for t in [
        "I'll pass this to Bob",
        "Nothing to pass.",
        "Something to report.",
        "Build failed.\n***",
        "The (pass) line was empty.\nso nothing ran",
        "Nightly checks:\n- build (fail)\n- lint (pass)",
        "- (pass)",
        "條件(pass)",
    ] {
        assert!(!ends_in_pass(t), "{t:?}");
    }
}

#[test]
fn a_reply_that_is_only_a_pass_says_nothing_whatever_closes_it() {
    for t in ["(pass)", "(pass)。", "(PASS)!", "'(pass)'", "**(pass)。**", "\n\n(pass)?\n", ""] {
        assert!(only_passes(t), "{t:?}");
    }
    for t in ["Done. (pass)", "Done.\n(pass)。", "- (pass)", "- lint (pass)", "I'll pass this to Bob"] {
        assert!(!only_passes(t), "{t:?}");
    }
}

#[test]
fn a_reply_that_says_something_and_passes_too_loses_only_the_pass() {
    for (reply, said) in [
        ("Done. (pass)", "Done."),
        ("All tests pass.\n\n(PASS)\n", "All tests pass."),
        ("Done. **(pass)**", "Done."),
        ("**Done.** (pass)", "**Done.**"),
        ("**Done. (pass)**", "**Done.**"),
        ("She said \"ship it. (pass).\"", "She said \"ship it.\""),
        ("沒有新郵件。(pass)。", "沒有新郵件。"),
        ("- one\n- two\n(pass)", "- one\n- two"),
    ] {
        assert_eq!(without_parting_pass(reply).as_deref(), Some(said), "{reply:?}");
    }
    for reply in ["The (pass) line was empty.", "- lint (pass)", "Reply (pass) to say nothing", "Use `(pass)`", "Done."]
    {
        assert_eq!(without_parting_pass(reply), None, "{reply:?}");
    }
}

#[test]
fn a_bot_lists_only_its_own_group_chats_that_work() {
    let dir = std::env::temp_dir().join(format!("codync-replies-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    let hub = Hub::new(store, "test-host".into(), identity, "test-token".into(), 19222);
    let at = |group: &str, member: &str, status: BotStatus, started: i64| {
        hub.set_runtime(&chats::id(group, member), |rt| {
            rt.status = status;
            rt.started_at = Some(started);
            rt.activity = "Reading".into();
        });
    };
    at("g2", "a", BotStatus::Working, 2);
    at("g1", "a", BotStatus::NeedsYou, 1);
    at("g3", "a", BotStatus::Idle, 3);
    at("g4", "ba", BotStatus::Working, 4);
    let rows = chats::working(&hub, "a");
    assert_eq!(
        rows,
        json!([
            {"group": "g1", "status": "needsYou", "activity": "Reading", "startedAt": 1},
            {"group": "g2", "status": "working", "activity": "Reading", "startedAt": 2},
        ]),
        "a's live ones, oldest first; not its idle one, nor another member's whose id ends the same"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test]
async fn a_bot_goes_out_without_a_group_chat_that_is_removed_mid_turn() {
    let dir = std::env::temp_dir().join(format!("codync-replies-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    let hub = Hub::new(store, "test-host".into(), identity, "test-token".into(), 19222);
    let member = bot("a", "Alice");
    hub.store.save_bot(&member).unwrap();
    let id = chats::id("g", "a");
    let room = crate::chat::work::as_side(&member, member.clone(), id.clone(), 0);
    hub.store.save_bot(&room).unwrap();
    hub.set_runtime(&id, |rt| rt.status = BotStatus::Working);
    let mut events = hub.events.subscribe();
    chats::forget(&hub, "g", "a");
    let mut last = None;
    while let Ok(event) = events.try_recv() {
        if event["type"] == "bot" && event["bot"]["id"] == "a" {
            last = Some(event);
        }
    }
    let last = last.expect("the member went out");
    assert_eq!(last["bot"]["groupChats"], json!([]), "its removed group chat is gone from it");
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_starts_its_own_task_from_its_group_chat_and_the_room_hears_it_start() {
    let dir = std::env::temp_dir().join(format!("codync-room-work-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
    let hub = Hub::new(store, "test-host".into(), identity, "test-token".into(), 19222);
    // The member's task works in its own folder: one that exists on every system (`/tmp` is no full path on Windows).
    // No seat free: its tasks wait, so nothing starts a thread here.
    let member = BotConfig { cwd: dir.to_string_lossy().into_owned(), max_threads: Some(0), ..bot("a", "Alice") };
    hub.store.save_bot(&member).unwrap();
    let group: BotConfig = serde_json::from_value(
        json!({"id": "g", "kind": "group", "name": "Crew", "members": ["a"], "cwd": "/nowhere"}),
    )
    .unwrap();
    hub.store.save_bot(&group).unwrap();
    let id = chats::id("g", "a");
    hub.store.save_bot(&crate::chat::work::as_side(&member, member.clone(), id.clone(), 0)).unwrap();
    let args = json!({"title": "Ship the fix", "brief": "The room decided: patch the login redirect."});
    let add = async |args: serde_json::Value| crate::chat::work::call(&hub, &id, "add_task", &args).await;
    let refusal = "add_task works only while you answer in this group chat";
    assert_eq!(add(args.clone()).await.unwrap_err().to_string(), refusal, "no room turn runs");

    hub.set_runtime(&id, |rt| {
        rt.status = BotStatus::Working;
        rt.lane = Some(Lane::main("g"));
    });
    let answer = add(args.clone()).await.expect("added");
    let task = answer["taskId"].as_str().unwrap().to_owned();
    assert!(answer["note"].as_str().is_some_and(|n| n.contains("this group chat")), "{answer}");
    // A chat of the bot's: its tasks may follow one another, as in its own chat.
    let after = json!({"title": "Then the docs", "brief": "Document it.", "after": task});
    let then = add(after).await.expect("follows the first");

    // The member's own work, tagged with the group; the box's tools work on it from the group chat too.
    let work = crate::chat::work::wire(&hub, &member);
    let row = work.as_array().unwrap().iter().find(|t| t["id"] == task.as_str()).expect("in the member's box");
    assert_eq!(row["group"], json!({"id": "g", "name": "Crew"}));
    assert!(row["source"].is_null(), "still the bot's own work");
    let status = crate::chat::work::call(&hub, &id, "work_status", &json!({})).await.expect("its box");
    assert!(status["tasks"].as_array().is_some_and(|t| t.len() == 2), "{status}");
    let steer = json!({"task": then["taskId"], "how": "first"});
    crate::chat::work::call(&hub, &id, "steer_task", &steer).await.expect("steered from the group chat");
    crate::chat::work::call(&hub, "a", "steer_task", &json!({"task": task, "how": "first"}))
        .await
        .expect("and from its own chat");

    // The room's line, from the member.
    let lines = hub.store.messages_after(&Lane::main("g"), 0, 10).unwrap();
    let line = lines.first().expect("a line in the group");
    assert_eq!((line.kind.as_str(), line.data["author"].as_str()), ("agent", Some("a")));
    assert_eq!(line.data["text"], "Started: Ship the fix");
    assert_eq!(line.data["groupTask"]["status"], "started");
    assert_eq!(line.data["groupTask"]["task"], task.as_str());
    // The member's own chat is told nothing: its box and memory are the same in both.
    assert!(hub.store.messages_after(&Lane::main("a"), 0, 10).unwrap().is_empty());

    // Stopped, the room hears no end from the host while a report will speak for it; tried again, that it starts
    // again; dropped while it waits, with no report coming, that it stopped.
    let last_line = || {
        let lines = hub.store.messages_after(&Lane::main("g"), 0, 20).unwrap();
        (lines.len(), lines.last().map(|l| l.data["groupTask"]["status"].clone()))
    };
    crate::chat::work::stop(&hub, "a", Some(&task)).expect("stopped");
    crate::chat::work::retry(&hub, "a", &task).expect("tried again");
    assert_eq!(last_line().1, Some(json!("started")));
    let before = last_line().0;
    crate::chat::work::drop_task(&hub, "a", &task).expect("dropped");
    assert_eq!(last_line(), (before + 1, Some(json!("stopped"))));

    // A member that left the group: the room hears nothing.
    hub.store.save_bot(&BotConfig { members: vec![], ..group }).unwrap();
    let crew = crate::chat::work::FromGroup { id: "g".into(), name: "Crew".into() };
    work::ended(&hub, "a", &crew, &task, "Ship the fix", work::Line::Failed, None);
    assert_eq!(last_line().0, before + 1);
    std::fs::remove_dir_all(dir).ok();
}

fn lines(said: &[(&str, &str)]) -> Vec<(String, String)> {
    said.iter().map(|(who, text)| ((*who).to_owned(), (*text).to_owned())).collect()
}

/// What an answer asks of the one that goes last, or tags, is read by that one in its turn: it starts none.
#[tokio::test(flavor = "multi_thread")]
async fn a_tag_in_an_answer_wakes_nobody() {
    let room = Room::with(&["a", "b", "c"]);
    room.script("a", &[("Friday?", "Monday. @b, is that fine? @c too?")]);
    room.script("b", &[("Friday?", "@a said Monday, and so do I. @all")]);
    room.send("@a @b Friday?", None).await;
    let said = lines(&[("a", "Monday. @b, is that fine? @c too?"), ("b", "@a said Monday, and so do I. @all")]);
    assert_eq!(room.said().await, said);
    assert_eq!(["a", "b", "c"].map(|member| room.prompts(member).len()), [1, 1, 0]);
    room.shutdown().await;
}
