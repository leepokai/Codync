use super::*;
use crate::prompt::{Element, NoteKind, Tag};
use codync_network::Access;
use serde_json::json;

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
    serde_json::from_value(json!({"id": id, "name": name, "backend": "claude", "cwd": "/tmp"})).expect("valid bot")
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

#[test]
fn mentions_pick_responders_and_no_mention_means_everyone() {
    let members = [bot("a", "Alice Chen"), bot("b", "Bob"), bot("c", "尼采課")];
    let ids = |m: &[BotConfig], text: &str| -> Vec<String> {
        responders(m, &[said(text)]).into_iter().map(|b| b.id.clone()).collect()
    };
    assert_eq!(ids(&members, "hi all"), ["a", "b", "c"]);
    assert_eq!(ids(&members, "@bob can you look"), ["b"]);
    assert_eq!(ids(&members, "@alicechen and @Alice"), ["a"]);
    assert_eq!(ids(&members, "@尼采課幫我整理"), ["c"], "CJK names can run into the message");
    assert_eq!(ids(&members, "@bobby?"), ["a", "b", "c"], "a longer word isn't a mention");
    assert_eq!(ids(&members, "@all go"), ["a", "b", "c"]);
    let mut reply = said("why?");
    reply.data["replyTo"] = json!({"id": "x", "author": "b", "text": "done"});
    let replied: Vec<String> = responders(&members, &[reply]).into_iter().map(|b| b.id.clone()).collect();
    assert_eq!(replied, ["b"], "a reply asks the bot it quotes");
}

#[test]
fn later_rounds_ask_only_the_members_another_member_mentioned() {
    let members = [bot("a", "Alice"), bot("b", "Bob"), bot("c", "Cara")];
    let by = |author: &str, text: &str, seq: i64| Entry {
        seq,
        kind: "agent".into(),
        data: json!({"text": text, "author": author}),
        ..said(text)
    };
    let asked_ids = |messages: &[Entry], asked: &[(&str, i64)]| -> Vec<String> {
        let asked = asked.iter().map(|(id, seq)| ((*id).to_owned(), *seq)).collect();
        cited(&members, messages, &asked).into_iter().map(|b| b.id.clone()).collect()
    };
    let ids = |messages: &[Entry]| asked_ids(messages, &[]);
    assert_eq!(ids(&[said("hi all"), by("a", "done", 2)]), Vec::<String>::new(), "nobody named: the room turn ends");
    let named = [said("hi"), by("a", "@bob check", 2)];
    assert_eq!(asked_ids(&named, &[("b", 2)]), Vec::<String>::new(), "Bob saw it and passed");
    assert_eq!(asked_ids(&named, &[("b", 1)]), ["b"], "Bob was asked before he was named");
    assert_eq!(ids(&[said("hi"), by("a", "@bob can you check?", 2)]), ["b"]);
    assert_eq!(
        ids(&[said("hi"), by("a", "@bob check", 2), by("b", "checked", 3)]),
        Vec::<String>::new(),
        "Bob already answered"
    );
    assert_eq!(ids(&[said("hi"), by("a", "@bob check", 2), by("b", "ok", 3), by("c", "@bob again", 4)]), ["b"]);
    assert_eq!(ids(&[said("hi"), by("a", "@alice @all over to you", 2)]), ["b", "c"], "not yourself");
    assert_eq!(
        ids(&[said("@cara look"), by("a", "ok", 2)]),
        Vec::<String>::new(),
        "the user's mentions pick the first round"
    );
    let late_turn = |late: &[Entry]| -> Vec<String> {
        let first = speakers(&members, &[said("@cara look")], Some(late), 0, &HashMap::new());
        first.into_iter().map(|b| b.id.clone()).collect()
    };
    assert_eq!(
        late_turn(&[by("a", "@bob check", 2)]),
        ["b"],
        "a late turn asks who the late answer names, from round 0"
    );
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

    /// `bot`'s agent has a prompt, written down whole.
    fn asked(&self, bot: &str) -> bool {
        std::fs::read_to_string(self.dir.join(bot).join("prompts.jsonl")).is_ok_and(|log| log.ends_with('\n'))
    }

    async fn settle(&self) {
        tokio::time::timeout(WAIT, async {
            loop {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let ids = ["a", "b"].map(|b| [b.to_owned(), self.thread(b)]);
                let idle = ids.iter().flatten().all(|b| self.hub.runtime(b).status == BotStatus::Idle);
                if idle && self.hub.bots_json(0).unwrap().iter().all(|b| b["status"] == "idle") {
                    break;
                }
            }
        })
        .await
        .unwrap_or_else(|_| {
            let ids = ["a", "b"].map(|b| [b.to_owned(), self.thread(b)]);
            let rts: Vec<_> = ids.iter().flatten().map(|b| (b.clone(), self.hub.runtime(b).status)).collect();
            let bots: Vec<_> =
                self.hub.bots_json(0).unwrap().iter().map(|b| (b["id"].clone(), b["status"].clone())).collect();
            panic!("room settles: {rts:?} {bots:?}")
        });
    }

    /// `bot`'s task from the group came back with `report`: its box has it, and the bot is to speak up about it.
    fn reports(&self, bot: &str, report: crate::chat::work::Report) {
        let key = format!("work.{bot}");
        let mut tasks: Vec<serde_json::Value> = self.hub.store.kv_get_json(&key).unwrap_or_default();
        tasks.push(json!({
            "id": report.task, "title": report.title, "brief": "x", "status": "done", "order": 1, "createdAt": 0,
            "source": {"kind": "bot"}, "chat": {"group": {"id": self.group, "name": "Crew"}}, "report": report,
        }));
        self.hub.store.kv_set_json(&key, &tasks).unwrap();
        let crew = crate::chat::work::FromGroup { id: self.group.clone(), name: "Crew".into() };
        speak::report(&self.hub, bot, &crew, report);
    }

    /// How the group's lines say `task` stands, oldest first.
    fn task_lines(&self, task: &str) -> Vec<String> {
        let said = self.hub.store.messages_after(&Lane::main(&self.group), 0, 100).unwrap();
        let of_task = said.iter().map(|e| &e.data["groupTask"]).filter(|line| line["task"] == task);
        of_task.map(|line| line["status"].as_str().unwrap().to_owned()).collect()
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
async fn room_turns_follow_mentions_and_end_when_everyone_passes() {
    let room = Room::new();
    let row = room.hub.store.bot(&room.group).unwrap().unwrap();
    assert_eq!(row.config.members, ["a", "b"], "members are deduplicated");
    let again = room
        .hub
        .create_bot(
            serde_json::from_value(json!({"id": "", "kind": "group", "name": "Dup", "members": ["b", "a"]})).unwrap(),
        )
        .unwrap();
    assert_eq!(again["id"], room.group, "the same bots reopen their group");

    let main = Lane::main(&room.group);
    room.send("hello everyone", None).await;
    room.settle().await;
    // `a` answers the user; `b` then sees a bot spoke last and passes. Nobody named anyone: no second round.
    assert_eq!(room.replies(&main), [("a".to_owned(), "reply: group".to_owned())]);
    let prompts = |bot: &str| std::fs::read_to_string(room.dir.join(bot).join("prompts.jsonl")).unwrap_or_default();
    assert_eq!((prompts("a").lines().count(), prompts("b").lines().count()), (1, 1));

    room.send("@b your turn", None).await;
    room.settle().await;
    assert_eq!(room.replies(&main).last().unwrap().0, "b", "only the mentioned bot answers");
    assert_eq!(room.replies(&main).len(), 2);
    let listed = room.hub.bot_value_for_test(&room.group);
    assert_eq!(listed["lastMessage"], "b: reply: group");

    // A member brings a teammate into the next round by naming it.
    room.send("@a PING", None).await;
    room.settle().await;
    assert_eq!(room.replies(&main).last().unwrap(), &("a".to_owned(), "@b over to you".to_owned()));
    assert!(
        prompts("b").lines().last().unwrap().contains(&room_line("a", "@b over to you")),
        "b is asked in round two"
    );
    assert_eq!(prompts("b").lines().count(), 3);
    let prompts = prompts("a");
    assert!(prompts.contains("Ship the release) with the user"), "members are told what the room is for: {prompts}");
    // The members' own chats stay private: the room's entries live in the group.
    assert!(room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty());
    room.shutdown().await;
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

    room.send("/pdf merge these", None).await;
    room.settle().await;
    let prompts = |id: &str| std::fs::read_to_string(room.dir.join(id).join("prompts.jsonl")).unwrap();
    let picked = room_line("user", &format!("{}\nThe user picked the \"PDF\" skill", NoteKind::Skill.open()));
    assert!(prompts("a").contains(&picked), "{}", prompts("a"));
    assert!(
        prompts("b").contains(&room_line("user", "/pdf merge these")),
        "a member without it reads what was typed: {}",
        prompts("b")
    );
    room.shutdown().await;
}

/// The user's reply to a message held further than the turn that reads it quotes that it is there, not its words.
#[tokio::test]
async fn a_reply_to_a_held_message_quotes_no_words_of_it_to_a_freer_turn() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    let held = json!({"text": "HELD words", "final": true, "author": "b", "level": "ask"});
    let held = room.hub.add_entry(&main, EntryKind::Agent, 1, &held).expect("added");
    room.send("@a about that", Some(&held.id)).await;
    room.settle().await;
    let prompts = std::fs::read_to_string(room.dir.join("a").join("prompts.jsonl")).unwrap();
    assert!(prompts.contains("about that") && !prompts.contains("HELD words"), "{prompts}");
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

#[tokio::test]
async fn stop_ends_the_room_turn_before_the_next_speaker() {
    let room = Room::new();
    room.send("BLOCK everyone look", None).await;
    room.until(|| room.hub.runtime(&room.thread("a")).status == BotStatus::Working, "a starts").await;
    crate::api::dispatch(&room.hub, &Caller::Local, "stop", json!({"botId": room.group})).await.unwrap();
    room.settle().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!room.asked("b"), "b never got a turn after Stop");
    assert!(room.replies(&Lane::main(&room.group)).iter().all(|(_, t)| t != "reply: group"));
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

/// One group chat per member and group, whose session goes on across room turns until it took `MAX_TURNS`; it goes
/// when the member leaves, and a new one answers when it comes back.
#[tokio::test]
async fn a_group_chat_keeps_its_session_and_goes_with_the_member() {
    let room = Room::new();
    let ask = async |text: &str| {
        room.send(text, None).await;
        room.settle().await;
        let prompts = std::fs::read_to_string(room.dir.join("a/prompts.jsonl")).unwrap();
        prompts.lines().last().unwrap().to_owned()
    };
    // The sessions `a`'s agent began (the fixture names every session alike); its own chat stays quiet here.
    let begun = || {
        let log = std::fs::read_to_string(room.dir.join("a/sessions.jsonl")).unwrap_or_default();
        log.lines().filter(|l| l.contains("\"session/new\"")).count()
    };
    let thread = room.thread("a");
    let row = || room.hub.store.bot(&thread).unwrap().filter(|r| !r.deleted);
    ask("@a first").await;
    assert_eq!(begun(), 1);
    let prompt = ask("@a second").await;
    assert_eq!(begun(), 1, "the same session");
    assert!(
        prompt.contains(&room_line("user", "@a second")) && !prompt.contains("@a first"),
        "only what's new: {prompt}"
    );
    // What the user said in the room reaches the member's dreaming as the user's words.
    let read = room.hub.store.conversation_since("a", std::slice::from_ref(&room.group), 0, 100).unwrap();
    assert!(read.iter().any(|e| e.data["text"] == "@a second"));

    // A session that took its room turns starts over, and reads the room's recent lines again.
    room.hub.store.kv_set(&chats::turns_key(&thread), &chats::MAX_TURNS.to_string()).unwrap();
    let prompt = ask("@a third").await;
    assert_eq!(begun(), 2, "a new session");
    assert!(prompt.contains("@a first"), "a new session reads the room: {prompt}");

    room.hub.update_bot(&json!({"id": room.group, "members": ["b"]})).unwrap();
    assert!(row().is_none(), "it left with the member");
    // Back in the group, the member answers from a new group chat, which keeps its session in turn.
    room.hub.update_bot(&json!({"id": room.group, "members": ["a", "b"]})).unwrap();
    ask("@a fourth").await;
    assert_eq!(begun(), 3, "a new thread, a new session");
    let prompt = ask("@a fifth").await;
    assert_eq!(begun(), 3, "the new thread keeps its session");
    assert!(!prompt.contains("@a fourth"), "only what's new: {prompt}");
    assert!(row().is_some_and(|r| r.config.is_group_chat() && r.session_id.is_some()));

    // The group's deletion takes its group chats with it.
    room.hub.delete_bot(&room.group).unwrap();
    assert!(row().is_none() && room.hub.store.kv_get(&chats::turns_key(&thread)).is_none());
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

/// The room stopped waiting for a member that ran long: its answer still asks who it names.
#[tokio::test]
async fn a_member_that_outlives_the_room_still_has_its_mentions_asked() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    // The fixture answers in two chunks 0.4 s apart, so a 200 ms wait always ends first.
    room.hub.groups.set_member_timeout(Duration::from_millis(200));
    room.send("@a PING take your time", None).await;
    room.until(|| room.asked("b"), "b is asked after the overdue answer").await;
    let prompts = std::fs::read_to_string(room.dir.join("b/prompts.jsonl")).unwrap();
    assert!(prompts.contains(&room_line("a", "@b over to you")), "b sees what named it: {prompts}");
    assert_eq!(room.replies(&main), [("a".to_owned(), "@b over to you".to_owned())]);
    room.shutdown().await;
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
    let group: BotConfig =
        serde_json::from_value(json!({"id": "g", "kind": "group", "name": "Crew", "members": ["a"], "cwd": "/tmp"}))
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

    // The line is the host's: it moves no read position of the member's in the room.
    assert_eq!(hub.store.last_spoke(&Lane::main("g"), "a"), 0);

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

    // The host's end line, when the member said nothing: with the result's first line.
    let crew = crate::chat::work::FromGroup { id: "g".into(), name: "Crew".into() };
    let result = "\nPatched the redirect in auth.rs; tests pass.\n\nDetails…";
    work::ended(&hub, "a", &crew, &task, "Ship the fix", work::Line::Done, Some((result, Access::Allow)));
    let lines = hub.store.messages_after(&Lane::main("g"), 0, 20).unwrap();
    let line = lines.last().unwrap();
    assert_eq!(line.data["text"], "Finished: Ship the fix\n\nPatched the redirect in auth.rs; tests pass.");
    assert_eq!(line.data["groupTask"]["summary"], "Patched the redirect in auth.rs; tests pass.");

    // A member that left the group: the room hears nothing.
    hub.store.save_bot(&BotConfig { members: vec![], ..group }).unwrap();
    work::ended(&hub, "a", &crew, &task, "Ship the fix", work::Line::Failed, None);
    assert_eq!(hub.store.messages_after(&Lane::main("g"), 0, 20).unwrap().len(), lines.len());
    std::fs::remove_dir_all(dir).ok();
}

/// A report of `task` that ended with `text`.
fn report(task: &str, text: &str) -> crate::chat::work::Report {
    serde_json::from_value(json!({"task": task, "title": "Ship the fix", "outcome": {"Ok": text}, "hops": 0})).unwrap()
}

#[tokio::test]
async fn a_report_comes_back_to_the_group_and_who_it_names_answers_once() {
    let room = Room::with(&["a", "b", "c"]);
    let main = Lane::main(&room.group);
    let done = crate::chat::work::Report { hops: 5, ..report("t1", "Done. SPEAK_NAME_B") };
    room.reports("a", done);
    room.until(|| room.replies(&main).len() >= 2, "a speaks and b answers").await;
    room.settle().await;
    let said = room.replies(&main);
    assert_eq!(said[0], ("a".to_owned(), "@b take a look".to_owned()), "the member tells the room: {said:?}");
    assert_eq!(said[1], ("b".to_owned(), "@c your turn".to_owned()), "who it named answers once: {said:?}");
    assert_eq!(said.len(), 2, "b naming c pulls nobody in: {said:?}");
    assert!(!room.asked("c"), "c was never asked");
    // What b sends on counts on in the report's chain (Limit conversation rounds).
    assert_eq!(["a", "b"].map(|bot| room.hub.team.last_hops(&room.thread(bot))), [5, 6]);
    let prompts = std::fs::read_to_string(room.dir.join("a").join("prompts.jsonl")).unwrap();
    assert!(prompts.contains("Your task \\\"Ship the fix\\\" (t1) finished"), "the report reached it: {prompts}");
    // Its own chat got neither the report nor a word of it.
    assert!(room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty());
    assert!(room.replies(&main).iter().all(|(_, t)| !t.starts_with("Finished")), "no host line when it spoke");

    // Nothing to say: the room still sees the task end, from the host.
    room.reports("a", report("t2", "SPEAK_SILENT"));
    room.until(|| !room.task_lines("t2").is_empty(), "the host's line").await;
    assert_eq!(room.task_lines("t2"), ["done"]);
    room.shutdown().await;
}

/// The host's line on how a task ended is held as its report is, whether the report's turn passed or failed: a turn
/// held as strictly reads it, a freer one only that there is a message. Any turn reads that of a report nothing holds.
#[tokio::test]
async fn the_rooms_line_on_how_a_task_ended_is_held_as_its_report_is() {
    let ask = Some(crate::access::Level::Ask);
    for (level, passes) in [(ask, true), (ask, false), (None, true)] {
        let room = Room::with(&["a", "b", "c"]);
        // An agent that lists no mode careful enough takes no held turn: its turn on the report fails.
        let careful = [json!({"id": "default", "name": "Default"})];
        let modes = json!({"modes": {"currentModeId": "default", "availableModes": careful}});
        for bot in if passes { ["a", "c"].as_slice() } else { &["c"] } {
            std::fs::write(room.dir.join(bot).join("modes.json"), modes.to_string()).unwrap();
        }
        let came = |level, task: &str, text: &str| crate::chat::work::Report { level, ..report(task, text) };
        room.reports("a", came(level, "t1", "SPEAK_SILENT found it"));
        room.until(|| !room.task_lines("t1").is_empty(), "the host's line").await;
        room.settle().await;
        let line = room.hub.store.messages_after(&Lane::main(&room.group), 0, 9).unwrap().pop().unwrap();
        let text = "Finished: Ship the fix\n\nSPEAK_SILENT found it";
        assert_eq!((line.data["text"].as_str(), line.data["level"].as_str()), (Some(text), level.map(|_| "ask")));
        let home = room.hub.store.messages_after(&Lane::main("a"), 0, 9).unwrap();
        assert_eq!(home.is_empty(), passes, "a report whose turn failed goes home: {home:?}");

        // The turn on the user's message is free, that on a held report held.
        room.send("@b hello", None).await;
        room.settle().await;
        room.reports("c", came(ask, "t2", "SPEAK_SILENT"));
        room.until(|| !room.task_lines("t2").is_empty(), "c's report").await;
        let reads = |bot: &str| {
            let prompts = std::fs::read_to_string(room.dir.join(bot).join("prompts.jsonl")).unwrap();
            [text, WITHHELD].map(|words| prompts.contains(&room_line("a", words)))
        };
        assert_eq!((reads("b"), reads("c")), ([level.is_none(), level.is_some()], [true, false]), "{level:?} {passes}");
        room.settle().await;
        room.shutdown().await;
    }
}

#[tokio::test]
async fn a_report_waits_for_the_running_room_turn_and_the_users_next_message_sends_it_home() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    // `a` holds the room turn (BLOCK) while its report arrives: it waits.
    room.send("@a BLOCK", None).await;
    room.until(|| room.hub.runtime(&room.thread("a")).status == BotStatus::Working, "a works").await;
    room.reports("a", report("t1", "Fixed it"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(room.replies(&main).is_empty(), "the report waits its turn");

    // The user writes: the report hadn't begun, so it goes to the member's own chat, and the room sees the task end.
    room.send("@b hello", None).await;
    // b's prompt shows the room's BLOCK too.
    for member in ["a", "b"] {
        std::fs::write(room.dir.join(member).join("release"), "").unwrap();
    }
    room.until(|| !room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty(), "a's own chat").await;
    room.settle().await;
    assert_eq!(room.task_lines("t1"), ["done"]);

    // A member that left the group: its report goes to its own chat.
    room.hub.update_bot(&json!({"id": room.group, "members": ["b"]})).unwrap();
    let before = room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().len();
    room.reports("a", report("t2", "Also fixed"));
    room.until(|| room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().len() > before, "home").await;
    room.shutdown().await;
}

#[tokio::test]
async fn the_groups_stop_sends_a_waiting_report_home() {
    let room = Room::new();
    room.send("@a BLOCK", None).await;
    room.until(|| room.hub.runtime(&room.thread("a")).status == BotStatus::Working, "a works").await;
    room.reports("a", report("t1", "Fixed it"));
    stop(&room.hub, &room.group);
    std::fs::write(room.dir.join("a").join("release"), "").unwrap();
    room.until(|| !room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty(), "a's own chat").await;
    room.settle().await;
    assert_eq!(room.task_lines("t1"), ["done"]);
    room.shutdown().await;
}

/// The user removes a task while its report waits for the running room turn: nobody hears what it came to, also when
/// their next message sends what waits home.
#[tokio::test]
async fn a_waiting_report_that_was_taken_back_is_told_nowhere() {
    let room = Room::new();
    let release = || ["a", "b"].map(|member| room.dir.join(member).join("release"));
    for user_writes in [false, true] {
        room.send("@a BLOCK", None).await;
        room.until(|| room.hub.runtime(&room.thread("a")).status == BotStatus::Working, "a works").await;
        room.reports("a", report("t1", "Fixed it"));
        room.hub.store.kv_set_json("work.a", &json!([])).unwrap();
        if user_writes {
            room.send("@b hello", None).await;
        }
        for file in release() {
            std::fs::write(file, "").unwrap();
        }
        room.settle().await;
        let prompts = std::fs::read_to_string(room.dir.join("a").join("prompts.jsonl")).unwrap();
        assert!(!prompts.contains("Fixed it") && room.task_lines("t1").is_empty(), "{prompts}");
        for file in release() {
            std::fs::remove_file(file).unwrap();
        }
    }
    assert!(room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty(), "nor does its own chat");
    room.shutdown().await;
}

/// A task that went on is stopped before its member told the room of its last report: the room sees it stopped, and
/// hears of that report once.
#[tokio::test]
async fn a_stopped_tasks_last_report_is_told_once() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    room.send("@a BLOCK", None).await;
    room.until(|| room.hub.runtime(&room.thread("a")).status == BotStatus::Working, "a works").await;
    room.reports("a", report("t1", "Fixed it"));
    let mut tasks: Vec<serde_json::Value> = room.hub.store.kv_get_json("work.a").unwrap();
    tasks[0]["status"] = "working".into();
    room.hub.store.kv_set_json("work.a", &tasks).unwrap();
    crate::chat::work::stop(&room.hub, "a", Some("t1")).unwrap();
    std::fs::write(room.dir.join("a").join("release"), "").unwrap();
    room.until(|| room.replies(&main).iter().any(|(_, text)| text == "Told the room"), "a tells of it").await;
    room.settle().await;
    let prompts = std::fs::read_to_string(room.dir.join("a").join("prompts.jsonl")).unwrap();
    assert_eq!(prompts.matches("Fixed it").count(), 1, "{prompts}");
    assert_eq!(room.task_lines("t1"), ["stopped"]);
    room.shutdown().await;
}

#[tokio::test]
async fn a_waiting_group_follow_up_is_cancelled_by_the_users_message_or_stop() {
    let room = Room::new();
    let follow_ups = || room.hub.routines.list("a")["followUps"].as_array().map_or(0, Vec::len);
    let cancelled = |note: &str| {
        let text = format!("Follow-up cancelled: {note}");
        room.hub.store.history(&room.group, i64::MAX, 100).unwrap().iter().any(|e| e.data["text"] == text.as_str())
    };
    for (note, by_stop) in [("Check the build", false), ("Check the deploy", true)] {
        room.send("@a BLOCK", None).await;
        room.until(|| room.hub.runtime(&room.thread("a")).status == BotStatus::Working, "a works").await;
        room.hub.routines.due_for_test(&room.hub, "a", Some(&room.group), note);
        assert_eq!(follow_ups(), 1, "it waits for the running room turn");
        if by_stop {
            stop(&room.hub, &room.group);
        } else {
            room.send("@b hello", None).await;
        }
        assert_eq!(follow_ups(), 0, "dropped");
        assert!(cancelled(note), "the group says so");
        // b's prompt shows the room's BLOCK too.
        for member in ["a", "b"] {
            std::fs::write(room.dir.join(member).join("release"), "").unwrap();
        }
        room.settle().await;
        for member in ["a", "b"] {
            std::fs::remove_file(room.dir.join(member).join("release")).ok();
        }
    }
    assert!(room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty(), "its own chat ran none");
    room.shutdown().await;
}

#[tokio::test]
async fn a_follow_up_set_in_the_group_comes_back_there() {
    let room = Room::new();
    let main = Lane::main(&room.group);
    room.hub.routines.due_for_test(&room.hub, "a", Some(&room.group), "Check the build");
    room.until(|| !room.replies(&main).is_empty(), "a speaks up in the group").await;
    room.settle().await;
    assert_eq!(room.replies(&main), [("a".to_owned(), "Told the room".to_owned())]);
    let prompts = std::fs::read_to_string(room.dir.join("a").join("prompts.jsonl")).unwrap();
    assert!(prompts.contains("Follow-up you set for yourself"), "{prompts}");
    let notices = room.hub.store.history(&room.group, i64::MAX, 100).unwrap();
    assert!(notices.iter().any(|e| e.data["text"] == "Follow-up · Check the build"), "its line is the group's");
    // Its own chat heard nothing of it.
    assert!(room.hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap().is_empty());
    room.shutdown().await;
}

/// The room stops waiting for a follow-up's turn that takes long. It is still the follow-up's until it ends: another
/// one it sets is the next in a row.
#[tokio::test]
async fn a_group_follow_ups_turn_that_outlives_the_room_is_still_the_follow_ups() {
    let room = Room::new();
    let (hub, chat) = (&room.hub, room.thread("a"));
    hub.groups.set_member_timeout(Duration::from_millis(50));
    hub.routines.due_for_test(hub, "a", Some(&room.group), "BLOCK");
    room.until(|| hub.runtime(&chat).status == BotStatus::Working && room.asked("a"), "a works").await;
    // Its room turn is over once another one there had its turn.
    room.send("@b hello", None).await;
    room.until(|| room.asked("b"), "the room went on").await;
    assert_eq!(hub.routines.follow_up_chain(&chat), Some(0), "its turn still runs");
    for member in ["a", "b"] {
        std::fs::write(room.dir.join(member).join("release"), "").unwrap();
    }
    room.until(|| hub.routines.follow_up_chain(&chat).is_none(), "its turn is over").await;
    room.shutdown().await;
}

/// Those due while an earlier one's turn there still runs, past what the room waits for any of them, have their turns after
/// it.
#[tokio::test]
async fn group_follow_ups_behind_a_long_turn_have_their_turns_after_it() {
    let room = Room::new();
    let (hub, main) = (&room.hub, Lane::main(&room.group));
    hub.groups.set_member_timeout(Duration::from_millis(50));
    for note in ["BLOCK", "Check the build", "Check the deploy"] {
        hub.routines.due_for_test(hub, "a", Some(&room.group), note);
    }
    room.until(|| hub.groups.idle(&room.group), "the room gave up on all three").await;
    assert!(room.replies(&main).is_empty(), "a is still at the first");
    std::fs::write(room.dir.join("a").join("release"), "").unwrap();
    room.until(|| room.replies(&main).len() == 3, "all were heard").await;
    room.shutdown().await;
}

/// So are reports, whose task counts as told only then. The user's next message sends one that still waits to the member's
/// own chat.
#[tokio::test]
async fn a_report_behind_a_long_turn_is_told_after_it_or_at_home_once_the_user_writes() {
    let room = Room::new();
    let (hub, main) = (&room.hub, Lane::main(&room.group));
    hub.groups.set_member_timeout(Duration::from_millis(50));
    let release = room.dir.join("a").join("release");
    let works = || hub.runtime(&room.thread("a")).status == BotStatus::Working;
    // Two that wait for the running room turn would share the next one, so each comes once the last was given up on.
    let gives_up = || room.until(|| hub.groups.idle(&room.group), "the room gave up on it");
    let at_home = || hub.store.messages_after(&Lane::main("a"), 0, 100).unwrap();

    hub.routines.due_for_test(hub, "a", Some(&room.group), "BLOCK");
    room.until(works, "a works").await;
    for task in ["t1", "t2"] {
        room.reports("a", report(task, "Fixed it"));
        gives_up().await;
    }
    assert!(room.replies(&main).is_empty(), "a is still at the first");
    std::fs::write(&release, "").unwrap();
    room.until(|| room.replies(&main).len() == 3, "both reports were heard after it").await;
    room.settle().await;
    assert!(at_home().is_empty(), "its own chat got neither");

    std::fs::remove_file(&release).unwrap();
    hub.routines.due_for_test(hub, "a", Some(&room.group), "BLOCK");
    room.until(works, "a works").await;
    room.reports("a", report("t3", "Fixed that too"));
    gives_up().await;
    assert!(at_home().is_empty(), "it waits for its turn there");
    room.send("@b hello", None).await;
    std::fs::write(&release, "").unwrap();
    room.until(|| !at_home().is_empty(), "a's own chat").await;
    assert_eq!(room.task_lines("t3"), ["done"]);
    room.settle().await;
    room.shutdown().await;
}

#[tokio::test]
async fn a_message_to_a_bot_is_refused_in_a_group_chat_with_the_way_to_ask() {
    let room = Room::new();
    let chat = room.thread("a");
    chats::sync(&room.hub, &room.group, &room.hub.store.bot("a").unwrap().unwrap().config).unwrap();
    let refused = crate::chat::work::acting_as(&room.hub, &chat, "send_message").unwrap_err().to_string();
    assert!(refused.contains("@-mention"), "{refused}");
    for tool in ["list_bots", "follow_up", "list_routines"] {
        assert_eq!(crate::chat::work::acting_as(&room.hub, &chat, tool).unwrap(), "a", "{tool} acts as its bot");
    }
    room.shutdown().await;
}

#[test]
fn a_members_task_line_asks_nobody_into_the_room() {
    let members = [bot("a", "Alice"), bot("b", "Bob")];
    let line = |text: &str, seq: i64| Entry {
        seq,
        kind: "agent".into(),
        data: json!({"text": text, "author": "a", "final": true, "groupTask": {"bot": "a", "status": "started"}}),
        ..said(text)
    };
    let ids = |found: Vec<&BotConfig>| -> Vec<String> { found.into_iter().map(|b| b.id.clone()).collect() };
    let asked = ids(responders(&members, &[said("@alice go"), line("Started: Ask @Bob about @all", 2)]));
    assert_eq!(asked, ["a"], "a task's title names nobody");
    let cited_ids = ids(cited(&members, &[said("hi"), line("Finished: @Bob check @all", 2)], &HashMap::new()));
    assert_eq!(cited_ids, Vec::<String>::new(), "nor does its result");
}
