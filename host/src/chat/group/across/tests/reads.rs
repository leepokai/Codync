//! What the desk shows of the laptop's group (`across::reading`), and that it keeps none of it.

use super::together::{REVIEWER, Two, until};
use crate::chat::group::across::{reading, rows};
use crate::chat::team::conversation;
use crate::remote::own_computers;
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use codync_network::Access;
use serde_json::{Value, json};

impl Two {
    /// The desk's row of the group.
    fn row(&self) -> BotConfig {
        rows(&self.desk.store).unwrap().pop().expect("the group's row")
    }

    /// The row as the desk's apps have it.
    fn shown(&self) -> Value {
        self.desk.bot_value(&self.row().id).unwrap()
    }

    /// Something said in the group on the laptop, no round for it.
    fn adds(&self, kind: EntryKind, data: &Value) -> Entry {
        self.laptop.add_entry(&Lane::main(&self.group), kind, 1, data).unwrap()
    }

    /// The desk has the message that says `text`.
    async fn reads(&self, text: &str) -> Entry {
        let has = || reading::since(&self.desk, 0).into_iter().find(|e| e.data["text"] == text);
        until(text, has).await
    }

    async fn reach(&self, reach: &str) {
        until(reach, || (self.shown()["ownedBy"]["reach"] == reach).then_some(())).await;
    }
}

#[tokio::test]
async fn a_members_computer_shows_the_group_as_its_owner_has_it_and_saves_none_of_it() {
    let two = Two::allowed().await;
    let mut events = two.desk.events.subscribe();
    let plan =
        two.adds(EntryKind::Agent, &json!({"text": "The plan.", "final": true, "author": "l", "cwd": "/secret"}));
    let quote = json!({"id": plan.id, "author": "l", "text": "The plan."});
    two.adds(EntryKind::Agent, &json!({"text": "Agreed.", "final": true, "author": REVIEWER, "replyTo": quote}));
    let read = two.reads("Agreed.").await;
    let first = two.reads("The plan.").await;
    assert_eq!(
        (&first.data["author"], &read.data["author"]),
        (&json!("lead@laptop"), &json!("r")),
        "each by who it is here"
    );
    assert_eq!(read.data["replyTo"], json!({"id": first.id, "author": "lead@laptop", "text": "The plan."}));
    assert!(first.seq < read.seq && first.data["cwd"].is_null(), "in order, and only what a chat shows");

    let row = two.row();
    let shown = two.shown();
    let group = row.owned_by.as_ref().unwrap().group.as_str();
    assert_eq!(shown["ownedBy"], json!({"computer": "laptop", "reach": "here", "group": group}));
    assert_eq!(shown["remoteMembers"][0]["id"], "lead@laptop");
    assert_eq!(shown["remoteMembers"][0]["avatarColor"], two.laptop.bot_value("l").unwrap()["avatarColor"], "as there");
    assert_eq!(shown["remoteMembers"].as_array().unwrap().len(), 1, "its own bot is a member here");
    assert_eq!(two.desk.store.history(&row.id, i64::MAX, 50).unwrap().len(), 0, "nothing is saved");
    let live = std::iter::from_fn(|| events.try_recv().ok()).any(|e| e["entry"]["id"] == read.id.as_str());
    assert!(live, "the apps heard it as it came");

    let mut taken = plan.data.clone();
    taken["removed"] = true.into();
    two.laptop.set_entry(&plan.id, &taken).unwrap();
    until("gone", || {
        reading::since(&two.desk, 0).iter().any(|e| e.id == first.id && e.data["removed"] == true).then_some(())
    })
    .await;
    two.ends().await;
}

#[tokio::test]
async fn cards_of_the_owners_stay_there() {
    let two = Two::allowed().await;
    let card = json!({"text": "Which one?", "decision": true, "status": "pending", "author": "l"});
    two.adds(EntryKind::Notice, &card);
    two.adds(EntryKind::Permission, &json!({"text": "Run it?", "status": "pending"}));
    two.adds(EntryKind::User, &json!({"text": "after them"}));
    two.reads("after them").await;
    let all = reading::since(&two.desk, 0);
    assert!(!all.iter().any(|e| ["Which one?", "Run it?"].iter().any(|text| e.data["text"] == *text)), "{all:?}");
    two.ends().await;
}

#[tokio::test]
async fn older_messages_come_from_the_owner_with_this_computers_work_between_them() {
    let two = Two::allowed().await;
    for n in 0..5 {
        two.adds(EntryKind::User, &json!({"text": format!("note {n}")}));
    }
    two.says("@Reviewer read them");
    let turn = two.turn().await;
    two.answers(&turn, "Read.", Access::Allow);
    two.reads("Read.").await;
    let row = two.row();
    let page = reading::history(&two.desk, &row, i64::MAX, 3).await.unwrap();
    let lines = |page: &[Value]| -> Vec<String> {
        page.iter().map(|e| e["data"]["text"].as_str().unwrap_or_default().to_owned()).collect()
    };
    // Its turn has a capsule there, by its name.
    assert_eq!(lines(&page), ["note 4", "@Reviewer read them", "Reviewer", "Read."]);
    let before = page[0]["seq"].as_i64().unwrap();
    let older = reading::history(&two.desk, &row, before, 2).await.unwrap();
    assert_eq!(lines(&older), ["note 2", "note 3"]);

    // The bot there finds them too, by the address its prompt gives.
    let at = format!("group:{}", row.id);
    assert!(Two::prompt(&turn).contains("note 4"));
    let bot = two.desk.store.bot("r").unwrap().unwrap().config;
    assert_eq!(conversation::at_address(&two.desk, &bot, &at).len(), 1);
    let asked = json!({"query": "note", "where": at, "limit": 2});
    let found = crate::chat::memory::tool_call(&two.desk, "r", "search_history", &asked).await.unwrap();
    assert_eq!((&found["results"][0]["text"], &found["results"][0]["from"]), (&json!("note 4"), &json!("user")));
    let asked = json!({"query": "note", "where": at, "limit": 2, "from": found["next"]});
    let found = crate::chat::memory::tool_call(&two.desk, "r", "search_history", &asked).await.unwrap();
    assert_eq!(found["results"][0]["text"], "note 2");
    two.ends().await;
}

#[tokio::test]
async fn nothing_can_be_read_while_the_owner_is_away_and_all_of_it_once_it_is_back() {
    let two = Two::allowed().await;
    two.adds(EntryKind::User, &json!({"text": "hello"}));
    two.reads("hello").await;
    two.reach("here").await;
    // Reach from anywhere is off on the desk, so it is in no account for now.
    two.desk.store.kv_set("cloud_enabled", "false").unwrap();
    two.adds(EntryKind::User, &json!({"text": "meanwhile"}));
    two.reach("refused").await;
    assert_eq!(reading::since(&two.desk, 0).len(), 0);
    assert_eq!(reading::history(&two.desk, &two.row(), i64::MAX, 5).await.unwrap(), [] as [Value; 0]);
    two.desk.store.kv_set("cloud_enabled", "true").unwrap();
    assert_eq!(reading::history(&two.desk, &two.row(), i64::MAX, 5).await.unwrap().len(), 3);
    two.laptop.network.slots()[0].node.shutdown().await;
    assert_eq!(reading::history(&two.desk, &two.row(), i64::MAX, 5).await.unwrap(), [] as [Value; 0]);
    two.ends().await;
}

#[tokio::test]
async fn nothing_of_it_is_left_once_the_owner_left_the_account() {
    let two = Two::allowed().await;
    two.adds(EntryKind::User, &json!({"text": "hello"}));
    two.reads("hello").await;
    own_computers::have_for_test(&two.desk, &[]);
    assert!(rows(&two.desk.store).unwrap().is_empty());
    assert_eq!(reading::since(&two.desk, 0).len(), 0);
    two.ends().await;
}

#[tokio::test]
async fn reading_it_here_marks_it_read_on_its_owner() {
    let two = Two::allowed().await;
    two.adds(EntryKind::Agent, &json!({"text": "News.", "final": true, "author": "l"}));
    until("unread", || (two.shown()["unread"].as_i64() > Some(0)).then_some(())).await;
    reading::seen(&two.desk, &two.row().id);
    until("read on both", || (two.shown()["unread"] == 0).then_some(())).await;
    assert_eq!(two.laptop.bot_value(&two.group).unwrap()["unread"], 0);
    two.ends().await;
}

#[tokio::test]
async fn a_computer_whose_bots_are_all_out_reads_nothing_more() {
    let two = Two::allowed().await;
    two.reach("here").await;
    // The desk missed that it was told.
    let mut group = two.cfg();
    group.remote_members.clear();
    two.laptop.store.save_bot(&group).unwrap();
    two.adds(EntryKind::User, &json!({"text": "just us"}));
    until("row gone", || rows(&two.desk.store).unwrap().is_empty().then_some(())).await;
    assert!(reading::since(&two.desk, 0).iter().all(|e| e.data["text"] != "just us"));
    two.ends().await;
}
