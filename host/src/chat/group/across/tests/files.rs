//! Files in a group across computers (`across::files`): the user's and a bot's, from either computer.

use super::together::{REVIEWER, Two, until};
use crate::chat::files as shared_files;
use crate::chat::group::across::files::{self, Which};
use crate::chat::group::across::{Op, ask, reading, writing};
use crate::chat::uploads;
use crate::store::{Entry, EntryKind, Lane};
use base64::Engine as _;
use codync_network::Access;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;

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
        let (root, id) = (uploads::root(&self.cfg()), uuid::Uuid::new_v4().to_string());
        let meta = uploads::append(&root, &id, "plan.png", 0, &picture(), true).unwrap().unwrap();
        let data = json!({"text": text, "attachments": [meta]});
        crate::chat::messages::post(&self.laptop, &self.cfg(), data).unwrap();
        id
    }

    async fn shows_on_desk(&self, text: &str) -> Entry {
        until(text, || reading::since(&self.desk, 0).into_iter().find(|e| e.data["text"] == text)).await
    }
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
    assert_eq!(sent.await.kind, EntryKind::User.as_str());
    let (path, _) = uploads::resolve(&uploads::root(&two.cfg()), &id).unwrap();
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
    let folder = std::env::temp_dir().join(format!("codync-share-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("plan.png"), picture()).unwrap();
    let own = shared_files::root("r");
    let mut taken = shared_files::snapshot(&own, &folder, "plan.png", None, &AtomicBool::new(false), None).unwrap();
    taken.commit();
    let data = json!({"text": "plan.png (1 MB)", "final": true, "author": "r", "files": [taken.meta]});
    let shared = two.desk.add_entry(&Lane::main(&turn.page), EntryKind::Agent, 1, &data).unwrap();
    writing::shares(&two.desk, "r", &shared);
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
    let _ = std::fs::remove_dir_all(folder);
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
