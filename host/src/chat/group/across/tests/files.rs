//! Files in a group across computers (`across::files`): the user's and a bot's, from either computer.

use super::Desk;
use super::together::{REVIEWER, Two, until};
use crate::LockExt;
use crate::chat::files::{self as shared_files, SharedFile};
use crate::chat::group::across::files::{self, Which};
use crate::chat::group::across::{Op, ask, reading, side_id, writing};
use crate::chat::team::conversation;
use crate::chat::uploads;
use crate::store::rounds::Question;
use crate::store::{Entry, EntryKind, Lane};
use base64::Engine as _;
use codync_network::{Access, Rule};
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// More than one piece.
fn picture() -> Vec<u8> {
    (0_u32..250_000).flat_map(u32::to_le_bytes).collect()
}

fn bytes(answer: &Value) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(answer["data"].as_str().expect("data")).expect("base64")
}

impl Two {
    /// All of a file as the desk's app reads it.
    async fn reads_all(&self, method: &str, mut args: Value) -> Vec<u8> {
        let mut all = Vec::new();
        loop {
            args["offset"] = all.len().into();
            let piece = self.app(method, args.clone()).await.unwrap();
            all.extend(bytes(&piece));
            if piece["size"] == all.len() {
                return all;
            }
        }
    }

    /// The user's message on the laptop with `picture` in it.
    fn sends_picture(&self, text: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.sends_as(&id, text);
        id
    }

    fn sends_as(&self, id: &str, text: &str) {
        let root = uploads::root(&self.cfg());
        let meta = uploads::append(&root, id, "plan.png", 0, &picture(), true).unwrap().unwrap();
        let data = json!({"text": text, "attachments": [meta]});
        crate::chat::messages::post(&self.laptop, &self.cfg(), data).unwrap();
    }

    /// The user takes back what they said on the laptop, or a bot there.
    fn takes_back(&self, text: &str) {
        let mut said = self.said(text).pop().expect("in the group");
        said.data["removed"] = true.into();
        self.laptop.set_entry(&said.id, &said.data);
    }

    /// The desk's Reviewer shares `file` in `turn`.
    fn shares(&self, turn: &Question, file: &SharedFile) {
        let data = json!({"text": format!("{} (1 MB)", file.name), "final": true, "author": "r", "files": [file]});
        let shared = self.desk.add_entry(&Lane::main(&turn.page), EntryKind::Agent, 1, &data).unwrap();
        writing::shares(&self.desk, "r", &shared);
    }

    async fn shows_on_desk(&self, text: &str) -> Entry {
        until(text, || reading::since(&self.desk, 0).into_iter().find(|e| e.data["text"] == text)).await
    }
}

/// [`picture`] as `bot` shared it, called `name`.
fn shared_by(bot: &str, name: &str) -> SharedFile {
    let folder = std::env::temp_dir().join(format!("codync-share-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), picture()).unwrap();
    let root = shared_files::root(bot);
    let mut taken = shared_files::snapshot(&root, &folder, name, None, &AtomicBool::new(false), None).unwrap();
    taken.commit();
    let _ = std::fs::remove_dir_all(folder);
    taken.meta.clone()
}

#[tokio::test]
async fn a_picture_sent_on_the_laptop_shows_on_the_desk_and_its_bot_reads_it() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let id = two.sends_picture("@Reviewer what is this?");
    let shown = two.shows_on_desk("@Reviewer what is this?").await;
    assert_eq!(shown.data["attachments"][0]["name"], "plan.png");
    assert_eq!(two.reads_all("readUpload", json!({"botId": row, "uploadId": id})).await, picture());

    let turn = two.turn().await;
    let bot = two.desk.store.bot("r").unwrap().unwrap().config;
    let (path, _) = uploads::resolve(&files::for_bot(&bot, &row), &id).expect("fetched before its turn");
    assert!(Two::prompt(&turn).contains(&path.display().to_string()));
    assert_eq!(std::fs::read(&path).unwrap(), picture());

    // Nothing of the group stays once the bot is out of it.
    two.laptop.update_bot(&json!({"id": two.group, "remoteMembers": []})).unwrap();
    until("files gone", || (!path.exists()).then_some(())).await;
    two.ends().await;
}

#[tokio::test]
async fn a_picture_sent_on_the_desk_is_in_the_group_and_no_longer_on_the_desk() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let root = uploads::data_root(&row);
    let id = uuid::Uuid::new_v4().to_string();
    uploads::append(&root, &id, "plan.png", 0, &picture(), true).unwrap();
    two.app("send", json!({"botId": row, "text": "", "attachments": [id]})).await.unwrap();
    let sent = until("the picture", || {
        let all = two.laptop.store.history(&two.group, i64::MAX, 20).unwrap();
        all.into_iter().find(|e| e.data["attachments"][0]["name"] == "plan.png")
    });
    let sent = sent.await;
    assert_eq!(sent.kind, EntryKind::User.as_str());
    let there = sent.data["attachments"][0]["id"].as_str().unwrap();
    let (path, _) = uploads::resolve(&uploads::root(&two.cfg()), there).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), picture());
    until("the desk's copy gone", || uploads::resolve(&root, &id).is_err().then_some(())).await;
    two.ends().await;
}

#[tokio::test]
async fn a_file_the_desks_bot_shares_in_its_turn_is_in_the_group_before_its_answer() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    two.says("@Reviewer draw it");
    let turn = two.turn().await;
    two.shares(&turn, &shared_by("r", "plan.png"));
    two.answers(&turn, "Drawn.", Access::Allow);

    let answer = until("the answer", || two.said("Drawn.").pop()).await;
    let file = two.said("plan.png").pop().expect("before it");
    assert!(file.seq < answer.seq);
    assert_eq!(file.data["author"], REVIEWER);
    let args = json!({"entryId": file.id, "fileId": file.data["files"][0]["id"], "offset": 0});
    let read = crate::api::dispatch(&two.laptop, &crate::api::devices::Caller::Local, "readFile", args).await.unwrap();
    assert_eq!(bytes(&read), picture()[..shared_files::CHUNK_SIZE]);

    let shown = two.shows_on_desk("plan.png (1 MB)").await;
    let args = json!({"entryId": shown.id, "fileId": shown.data["files"][0]["id"]});
    assert_eq!(two.reads_all("readFile", args).await, picture());
    assert!(two.desk.store.unsent(&row).unwrap().is_empty());
    two.ends().await;
}

#[tokio::test]
async fn a_computer_hands_out_only_what_is_in_the_group_or_on_its_way_there() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let owner = reading::row(&two.desk, &row).unwrap().1;
    let member = two.cfg().remote_members[0].clone();
    // Another chat's files on either side, and one the desk's user has yet to send.
    let id = || uuid::Uuid::new_v4().to_string();
    let (laptops, desks, draft) = (id(), id(), id());
    for (root, id) in [("l", &laptops), ("r", &desks), (row.as_str(), &draft)] {
        uploads::append(&uploads::data_root(root), id, "own.txt", 0, b"private", true).unwrap();
    }
    let get = async |id: &str| files::get(&two.desk, &owner, &owner.group, Which::Upload(id), 0).await;
    assert!(get(&laptops).await.is_err());
    for id in [&desks, &draft] {
        let got = files::get(&two.laptop, &member, &two.group, Which::Upload(id), 0).await;
        assert!(got.is_err(), "{got:?}");
    }
    // A file of a card that stays on the laptop.
    let data = json!({"text": "Which?", "final": true, "author": "l", "decision": true, "files": [{"id": laptops,
        "name": "own.txt", "size": 7, "sha256": ""}]});
    let card = two.laptop.add_entry(&Lane::main(&two.group), EntryKind::Agent, 1, &data).unwrap();
    let which = Which::Shared { message: &card.id, file: &laptops };
    assert!(files::get(&two.desk, &owner, &owner.group, which, 0).await.is_err());
    // No path is ever a name.
    let post = json!({"group": two.group, "id": "x", "text": "", "level": "allow",
        "files": [{"id": "../../x", "name": "a.txt", "size": 1}]});
    assert!(ask(&two.desk, &owner, Op::Post, post).await.is_err());
    two.ends().await;
}

#[tokio::test]
async fn an_upload_in_the_group_is_handed_out_only_while_a_message_there_names_it() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let owner = reading::row(&two.desk, &row).unwrap().1;
    let get = async |which: Which<'_>| files::get(&two.desk, &owner, &owner.group, which, 0).await;
    let sent = two.sends_picture("look at this");
    assert!(get(Which::Upload(&sent)).await.is_ok());
    let file = shared_by("l", "notes.txt");
    let data = json!({"text": "my notes", "final": true, "author": "l", "files": [file]});
    let said = two.laptop.add_entry(&Lane::main(&two.group), EntryKind::Agent, 1, &data).unwrap();
    let shared = Which::Shared { message: &said.id, file: &file.id };
    assert!(get(shared).await.is_ok());
    for text in ["look at this", "my notes"] {
        two.takes_back(text);
    }
    assert!(get(Which::Upload(&sent)).await.is_err(), "it was taken back");
    assert!(get(shared).await.is_err(), "it was taken back");

    // One the laptop's user has yet to send there, also once the desk says it is in a message of its own.
    let (root, draft) = (uploads::root(&two.cfg()), uuid::Uuid::new_v4().to_string());
    uploads::append(&root, &draft, "own.txt", 0, b"private", true).unwrap();
    assert!(get(Which::Upload(&draft)).await.is_err());
    let post = json!({"group": two.group, "id": "x", "text": "", "level": "allow",
        "files": [{"id": draft, "name": "own.txt", "size": 7}]});
    assert!(ask(&two.desk, &owner, Op::Post, post).await.is_err());
    assert!(get(Which::Upload(&draft)).await.is_err());
    assert_eq!(uploads::read(&root, &draft, 0, 100).unwrap().0, b"private");
    two.ends().await;
}

#[tokio::test]
async fn a_hidden_file_the_desks_bot_shares_is_in_the_group_by_its_name() {
    let two = Two::allowed().await;
    two.reading().await;
    two.says("@Reviewer what do we ignore?");
    two.shares(&two.turn().await, &shared_by("r", ".gitignore"));
    let said = until("the file", || two.said(".gitignore").pop()).await;
    assert_eq!(said.data["files"][0]["name"], ".gitignore");
    two.ends().await;
}

#[tokio::test]
async fn a_bots_file_never_takes_the_place_of_one_the_user_sent() {
    let two = Two::allowed().await;
    two.reading().await;
    let file = shared_by("r", "plan.png");
    two.sends_as(&file.id, "@Reviewer draw it anew");
    two.shares(&two.turn().await, &file);
    until("the bot's", || two.said("plan.png").pop()).await;
    let (path, _) = uploads::resolve(&uploads::root(&two.cfg()), &file.id).expect("the user's is still there");
    assert_eq!(std::fs::read(path).unwrap(), picture());
    two.ends().await;
}

#[tokio::test]
async fn a_message_the_laptop_refuses_brings_no_file_there() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let owner = reading::row(&two.desk, &row).unwrap().1;
    // Nothing can be fetched meanwhile: what is refused is so before that.
    let fetching = files::FETCHING.lock().await;
    let post = async |bot: Value| {
        let args = json!({"group": two.group, "id": "x", "text": "see", "level": "allow", "bot": bot, "waits": "w",
            "files": [{"id": uuid::Uuid::new_v4().to_string(), "name": "a.txt", "size": 1}]});
        let refused = tokio::time::timeout(Duration::from_secs(10), ask(&two.desk, &owner, Op::Post, args)).await;
        refused.expect("refused at once").unwrap_err().to_string()
    };
    let refused = post("c".into()).await;
    assert!(refused.contains("takes no part"), "{refused}");
    let rule = Rule::new(Access::Deny, "*@desk", "*").unwrap();
    crate::access::set_network(&two.laptop.store, "home", &[rule]).unwrap();
    let refused = post(Value::Null).await;
    assert!(refused.contains("access rules"), "{refused}");
    drop(fetching);

    // One that is refused once its files are there: what it quotes is no message of the group's.
    crate::access::set_network(&two.laptop.store, "home", &[]).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let meta = uploads::append(&uploads::data_root(&row), &id, "plan.png", 0, &picture(), true).unwrap().unwrap();
    let data = json!({"text": "this one", "attachments": [meta], "status": "queued", "clientNonce": "n",
        "waitsFor": "laptop", "replyTo": {"id": format!("gone@{row}"), "text": "?"}});
    let waits = two.desk.add_entry(&Lane::main(&row), EntryKind::User, 1, &data).unwrap();
    writing::deliver(&two.desk, &row);
    let stands = || two.desk.store.entry(&waits.id).unwrap().data["status"].clone();
    until("refused", || (stands() == "failed").then_some(())).await;
    let left = std::fs::read_dir(uploads::root(&two.cfg())).map_or(0, Iterator::count);
    assert_eq!(left, 0, "nothing of it stays");
    two.ends().await;
}

impl Desk {
    /// The laptop asks for a turn about a file, which nobody has.
    async fn turn_with_file(&self, id: &str) {
        let messages = json!([{"from": "user", "text": "Look", "asks": true,
            "files": [{"id": uuid::Uuid::new_v4().to_string(), "name": "plan.png", "size": 4}]}]);
        let turn = json!({"group": "g1", "bot": "r", "id": id, "level": "allow", "messages": messages});
        assert_eq!(self.call(Op::Turn, turn).await.unwrap(), json!({"taken": true}));
    }

    async fn has_no_file_on_its_way(&self) {
        until("the end of it", || self.hub.group_turns.fetching.locked().is_empty().then_some(())).await;
    }
}

#[tokio::test]
async fn a_turn_whose_files_are_on_their_way_ends_with_the_group() {
    let desk = Desk::in_group().await;
    let row = desk.row().unwrap().id;
    let fetching = files::FETCHING.lock().await;
    desk.turn_with_file("t1").await;
    // The user deletes the group on the desk.
    desk.hub.delete_bot(&row).unwrap();
    drop(fetching);
    desk.has_no_file_on_its_way().await;
    assert!(desk.hub.store.question("t1").unwrap().is_none(), "the bot has no turn");
    assert!(conversation::with_peer(&desk.hub.store, &side_id(&row)).is_empty(), "nor a page with the group");
}

#[tokio::test]
async fn a_turn_whose_file_cant_be_fetched_says_so_to_the_bot_and_is_counted() {
    let desk = Desk::in_group().await;
    desk.turn_with_file("t1").await;
    desk.has_no_file_on_its_way().await;
    let prompt = Two::prompt(&desk.question("t1"));
    assert!(prompt.contains("isn't on this computer") && prompt.contains("plan.png"), "{prompt}");
    let events = desk.hub.analytics.take_events();
    let served = events.iter().filter(|e| e["event"] == "group_remote_turn_served");
    let outcomes: Vec<&Value> = served.map(|e| &e["properties"]["outcome"]).collect();
    assert_eq!(outcomes, ["taken", "incomplete"]);
}

/// The desk's host starts again while a turn's files are on their way there, and knows nothing of the turn.
#[tokio::test]
async fn a_turn_the_desk_lost_while_its_files_came_is_asked_for_again() {
    let two = Two::allowed().await;
    two.reading().await;
    let fetching = files::FETCHING.lock().await;
    two.sends_picture("@Reviewer what is this?");
    let on_their_way = || !two.desk.group_turns.fetching.locked().is_empty();
    until("the turn", || on_their_way().then_some(())).await;
    two.desk.group_turns.fetching.locked().clear();
    drop(fetching);
    let turn = two.turn().await;
    assert!(Two::prompt(&turn).contains("plan.png"));
    two.answers(&turn, "A plan.", Access::Allow);
    until("the answer", || two.said("A plan.").pop()).await;
    two.settles().await;
    assert!(two.said("couldn't answer").is_empty());
    two.ends().await;
}
