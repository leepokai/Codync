//! What is written on the desk for the laptop's group (`across::writing`): it goes to the laptop, as the user's or the
//! bot's, or waits on the desk while that one is away.

use super::together::{REVIEWER, Two, until};
use crate::agent::bot::{RecallAsk, RecallRefused};
use crate::api::devices::Caller as From;
use crate::chat::group::across::writing::{self, Sent};
use crate::chat::group::across::{Op, ask, ended, reading, rows};
use crate::chat::rounds;
use crate::store::rounds::{Levels, Question, UnderWay};
use crate::store::{Entry, EntryKind, Lane, now_ms};
use codync_network::{Access, Rule};
use serde_json::{Value, json};

impl Two {
    /// The desk's row, once the desk reads the group.
    pub async fn reading(&self) -> String {
        let row = rows(&self.desk.store).unwrap().pop().expect("the group's row").id;
        until("reading", || reading::is_here(&self.desk, &row).then_some(())).await;
        row
    }

    /// A call of the desk's app.
    pub async fn app(&self, method: &str, args: Value) -> anyhow::Result<Value> {
        crate::api::dispatch(&self.desk, &From::Local, method, args).await
    }

    /// What the group has on the laptop that says `text`.
    pub fn said(&self, text: &str) -> Vec<Entry> {
        let all = self.laptop.store.history(&self.group, i64::MAX, 50).unwrap();
        all.into_iter().filter(|e| e.data["text"].as_str().is_some_and(|said| said.contains(text))).collect()
    }

    async fn goes_away(&self) {
        self.laptop.network.slots()[0].node.shutdown().await;
    }

    /// What waits on the desk.
    fn waits(&self, row: &str) -> Vec<String> {
        let waits = self.desk.store.unsent(row).unwrap();
        waits.iter().map(|e| e.data["text"].as_str().unwrap().to_owned()).collect()
    }

    /// What the desk reported of the messages written there so far and whose they were, and of the user's Edits.
    fn reported(&self) -> Vec<String> {
        let events = self.desk.analytics.take_events().into_iter();
        let posts = events.filter_map(|e| {
            let from = match e["event"].as_str()? {
                "group_remote_post" => e["properties"]["from"].as_str()?,
                "queued_message_recalled" => "edit",
                _ => return None,
            };
            Some(format!("{from} {}", e["properties"]["outcome"].as_str()?))
        });
        posts.collect()
    }
}

#[tokio::test]
async fn what_the_user_writes_on_the_desk_is_theirs_in_the_group_and_answered_there() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let sent = json!({"botId": row, "text": "@Reviewer is it done?", "clientNonce": "n1"});
    let shown = two.app("send", sent.clone()).await.unwrap()["entry"].clone();
    let said = two.said("is it done?").pop().expect("in the group");
    assert_eq!(said.kind, EntryKind::User.as_str());
    assert_eq!(said.data["fromComputer"], "desk");
    assert_eq!(shown["id"], format!("{}@{row}", said.id), "the desk's app has it as the group does");
    let kept = two.desk.store.history(&row, i64::MAX, 50).unwrap();
    assert!(!kept.iter().any(|e| e.kind == EntryKind::User.as_str()), "and the desk keeps none");

    let turn = two.turn().await;
    assert!(Two::prompt(&turn).contains("is it done?"));
    two.answers(&turn, "Nearly.", Access::Allow);
    let quoted = until("answer", || reading::since(&two.desk, 0).into_iter().find(|e| e.data["text"] == "Nearly."));
    let quoted = quoted.await.id;
    // Its answer got lost, so the app sends it again.
    two.app("send", sent).await.unwrap();
    assert_eq!(two.said("is it done?").len(), 1);

    let reply = json!({"botId": row, "text": "When?", "clientNonce": "n2", "replyTo": quoted});
    two.app("send", reply).await.unwrap();
    assert_eq!(two.said("When?")[0].data["replyTo"]["author"], REVIEWER);
    two.turn().await;
    two.ends().await;
}

#[tokio::test]
async fn it_is_held_to_what_the_laptops_rules_let_the_desk_do() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let rules = |access| Rule::new(access, "*@desk", "*").unwrap();
    crate::access::set_network(&two.laptop.store, "home", &[rules(Access::Ask)]).unwrap();
    two.app("send", json!({"botId": row, "text": "@Reviewer look"})).await.unwrap();
    let round = two.laptop.store.open_round(&two.group).unwrap().expect("a round");
    assert_eq!(round.level(), Access::Ask);

    crate::access::set_network(&two.laptop.store, "home", &[rules(Access::Deny)]).unwrap();
    let refused = two.app("send", json!({"botId": row, "text": "and this"})).await.unwrap_err().to_string();
    assert!(refused.contains("access rules"), "{refused}");
    assert_eq!(two.said("and this").len() + two.waits(&row).len(), 0);
    assert_eq!(two.reported(), ["user delivered", "user refused"]);
    two.ends().await;
}

#[tokio::test]
async fn it_answers_no_card_that_waits_on_the_laptop_and_runs_no_command() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let refused = two.app("send", json!({"botId": row, "text": "/side what is this?"})).await;
    assert!(refused.unwrap_err().to_string().contains("/side"));
    // One the desk's app didn't stop is only words.
    let owner = reading::row(&two.desk, &row).unwrap().1;
    let args = json!({"group": two.group, "id": "x", "text": "/side what is this?", "level": "allow"});
    ask(&two.desk, &owner, Op::Post, args).await.unwrap();
    assert!(two.said("/side")[0].data["side"].is_null());
    two.ends().await;
}

#[tokio::test]
async fn while_the_laptop_is_away_it_waits_on_the_desk_and_can_be_taken_back() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    two.goes_away().await;
    let send = async |text: &str| two.app("send", json!({"botId": row, "text": text})).await.unwrap()["entry"].clone();
    let first = send("one").await;
    assert_eq!((&first["data"]["status"], &first["data"]["waitsFor"]), (&json!("queued"), &json!("laptop")));
    let second = send("two").await;
    send("three").await;
    assert_eq!(two.waits(&row), ["one", "two", "three"]);

    two.app("unqueue", json!({"botId": row, "entryId": first["id"]})).await.unwrap();
    let edit = json!({"botId": row, "entryId": second["id"]});
    assert_eq!(two.app("recallQueued", edit.clone()).await.unwrap()["text"], "two");
    assert_eq!(two.app("recallQueued", edit).await.unwrap()["refused"], "gone");
    assert_eq!(two.waits(&row), ["three"]);
    // All the desk can show of the group, and a host that starts leaves it to wait.
    let shown = two.app("history", json!({"botId": row})).await.unwrap();
    assert_eq!(shown["entries"].as_array().unwrap().len(), 1);
    assert!(crate::chat::messages::left_queued(&two.desk).is_empty());
    assert_eq!(
        two.reported(),
        ["user queued", "user queued", "user queued", "user deleted", "edit recalled", "edit failed"]
    );
    two.ends().await;
}

/// The laptop goes just as the desk's user writes: the first message is on its way to it still when the second is written,
/// and the app sends the first again.
#[tokio::test]
async fn what_is_written_while_a_message_is_on_its_way_waits_behind_it() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let send = async |text: &str| {
        two.app("send", json!({"botId": row, "text": text, "clientNonce": text})).await.unwrap()["entry"]["id"].clone()
    };
    let ((), first, _, again) = tokio::join!(two.goes_away(), send("one"), send("two"), send("one"));
    assert_eq!(two.waits(&row), ["one", "two"]);
    assert_eq!(first, again);
    two.ends().await;
}

/// An app puts the answer among the messages it shows, as it does what it reads.
#[tokio::test]
async fn an_app_is_told_the_place_of_a_message_that_waits() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    two.goes_away().await;
    let sent = json!({"botId": row, "text": "one", "clientNonce": "n1"});
    let answered = two.app("send", sent.clone()).await.unwrap()["entry"].clone();
    let again = two.app("send", sent).await.unwrap()["entry"].clone();
    let shown = two.app("history", json!({"botId": row})).await.unwrap()["entries"][0].clone();
    assert!(shown["seq"].as_i64().unwrap() > reading::place(reading::LAST, 0), "below all the laptop has: {shown}");
    assert_eq!((&answered["seq"], &again["seq"]), (&shown["seq"], &shown["seq"]));
    two.ends().await;
}

/// Also on a page the laptop answers: one that waits is the newest, one it refused stands where it was.
#[tokio::test]
async fn what_has_yet_to_reach_the_laptop_keeps_its_place_among_the_messages() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let cfg = reading::row(&two.desk, &row).unwrap().0;
    let says = |text: &str| {
        two.laptop
            .add_entry(&Lane::main(&two.group), EntryKind::User, 1, &json!({"text": text, "final": true}))
            .unwrap()
    };
    let old = says("old");
    let refused = json!({"text": "refused", "status": "failed", "waitsFor": "laptop", "after": old.seq});
    two.desk.add_entry(&Lane::main(&row), EntryKind::User, 1, &refused).unwrap();
    says("new");
    // The desk hands on what waits whenever it reads news: it reads none any more.
    reading::forget(&two.desk, &row);
    let waits = json!({"text": "waits", "status": "queued", "waitsFor": "laptop"});
    two.desk.add_entry(&Lane::main(&row), EntryKind::User, 1, &waits).unwrap();
    let page = reading::history(&two.desk, &cfg, i64::MAX, 2).await.unwrap();
    let texts: Vec<&Value> = page.iter().map(|e| &e["data"]["text"]).collect();
    assert_eq!(texts, ["old", "refused", "new", "waits"]);
    two.ends().await;
}

/// An app that was closed as they were written has them only from there: it saves nothing of such a group.
#[tokio::test]
async fn while_the_laptop_is_away_an_app_opened_anew_gets_what_waits_and_what_was_refused() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    two.goes_away().await;
    two.app("send", json!({"botId": row, "text": "waits"})).await.unwrap();
    let refused = json!({"text": "refused", "status": "failed", "waitsFor": "laptop", "error": "No", "after": 1});
    two.desk.add_entry(&Lane::main(&row), EntryKind::User, 1, &refused).unwrap();
    two.desk.add_entry(&Lane::main(&row), EntryKind::Notice, 1, &json!({"text": "a line"})).unwrap();
    until("away", || (!reading::is_here(&two.desk, &row)).then_some(())).await;
    let page = two.app("history", json!({"botId": row})).await.unwrap()["entries"].clone();
    let texts: Vec<&Value> = page.as_array().unwrap().iter().map(|e| &e["data"]["text"]).collect();
    assert_eq!(texts, ["waits", "refused"]);
    two.ends().await;
}

#[tokio::test]
async fn a_bot_of_the_desk_writes_only_as_itself_and_where_it_was_let_in() {
    let two = Two::allowed().await;
    let row = reading::row(&two.desk, &two.reading().await).unwrap().0;
    let sent = writing::says(&two.desk, &row, "r", "The build is green.", Access::Ask).await.unwrap();
    assert!(matches!(sent, Sent::There(_)));
    let said = two.said("The build is green.").pop().expect("in the group");
    assert_eq!((&said.data["author"], &said.data["level"]), (&json!(REVIEWER), &json!("ask")));
    assert!(rounds::open_questions(&two.desk).is_empty(), "it asks nobody");

    let owner = row.owned_by.unwrap();
    let post = async |group: &str, bot: &str| {
        let args = json!({"group": group, "id": "x", "bot": bot, "text": "hello", "level": "allow"});
        ask(&two.desk, &owner, Op::Post, args).await
    };
    assert!(post(&two.group, "c").await.is_err(), "no member");
    assert!(post(&two.group, "l").await.is_err(), "one of the laptop's");
    let other = json!({"id": "", "name": "Private", "kind": "group", "members": ["l"]});
    let other = two.laptop.create_bot(serde_json::from_value(other).unwrap()).unwrap();
    assert!(post(other["id"].as_str().unwrap(), "r").await.is_err(), "another group");
    two.ends().await;
}

#[tokio::test]
async fn what_comes_of_work_it_handed_out_is_said_in_the_group_later() {
    let two = Two::allowed().await;
    two.reading().await;
    two.says("@Reviewer check the build");
    let turn = two.turn().await;
    let desk = &two.desk;
    // Its turn is over, and a task it handed out goes on.
    let task = |change: &dyn Fn(&mut Question)| {
        let id = &turn.id;
        desk.change_rounds(|c| {
            let mut question = c.question(id)?.unwrap();
            change(&mut question);
            c.save(&question)
        })
        .unwrap();
    };
    let mut so_far = UnderWay::default();
    so_far.say("On it.".into(), Levels::default());
    so_far.told = true;
    task(&|question| question.under_way = Some(so_far.clone()));
    two.answers(&turn, "It passed.", Access::Allow);
    until("the result", || two.said("It passed.").pop()).await;
    assert_eq!(two.said("It passed.")[0].data["author"], REVIEWER);
    two.settles().await;
    assert_eq!(two.said("It passed.").len(), 1);
    two.ends().await;
}

#[tokio::test]
async fn an_answer_the_laptop_never_came_back_for_is_said_once_it_can_be() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    two.says("@Reviewer check the build");
    let turn = two.turn().await;
    two.goes_away().await;
    two.answers(&turn, "It passed.", Access::Allow);
    let turned = || two.desk.store.question(&turn.id).unwrap().unwrap();
    ended(&two.desk, &turned(), now_ms());
    assert!(two.waits(&row).is_empty() && !turned().heard, "the laptop may still ask");
    ended(&two.desk, &turned(), now_ms() + 10 * 60 * 1000);
    assert_eq!(two.waits(&row), ["It passed."]);
    assert!(turned().heard);
    let bots = writing::take_back(&two.desk, &row, "none", Some(RecallAsk::default()));
    assert_eq!(bots.unwrap_err(), RecallRefused::Gone);
    two.ends().await;
}

#[tokio::test]
async fn a_reaction_and_a_stop_on_the_desk_reach_the_group() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    let data = json!({"text": "Shipped.", "final": true, "author": "l"});
    let said = two.laptop.add_entry(&Lane::main(&two.group), EntryKind::Agent, 1, &data).unwrap();
    let theirs = until("it", || reading::since(&two.desk, 0).into_iter().find(|e| e.data["text"] == "Shipped.")).await;
    let shown = two.app("react", json!({"entryId": theirs.id, "emoji": "🎉"})).await.unwrap();
    assert_eq!(shown["entry"]["data"]["reactions"], json!(["🎉"]));
    assert_eq!(two.laptop.store.entry(&said.id).unwrap().data["reactions"], json!(["🎉"]));

    two.says("@Reviewer dig in");
    two.turn().await;
    two.app("stop", json!({"botId": row})).await.unwrap();
    two.settles().await;
    until("end on the desk", || (!rounds::open_questions(&two.desk).iter().any(Question::waits)).then_some(())).await;
    two.ends().await;
}

#[tokio::test]
async fn a_group_the_user_deletes_on_the_desk_goes_on_without_its_bot() {
    let two = Two::allowed().await;
    let row = two.reading().await;
    two.app("deleteBot", json!({"botId": row})).await.unwrap();
    until("out of the group", || two.cfg().remote_members.is_empty().then_some(())).await;
    assert!(!two.said("taken out").is_empty());
    two.ends().await;
}
