//! A bot of this computer in a group another of the user's computers owns (docs/plans/remote-computers-and-groups/groups.md):
//! a real host, the desk, with a scripted agent, called over a real connection by the test's own nodes. One of them, the
//! laptop, is in the desk's account and owns the group.

use codync_network::{Call, CallError, Caller, Connector, Frame, Node};
use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::Duration;

const FLOW: Duration = Duration::from_mins(1);

/// Another computer in the desk's network, for which the test speaks.
struct Computer {
    node: Node,
    dir: PathBuf,
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Computer {
    async fn join(desk: &Host, name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("codync-group-e2e-{}", uuid::Uuid::new_v4()));
        let (node, _) = Node::start(&dir, &Connector::Private).await.expect("start a node");
        let invite = desk.call("networkInvite", json!({})).await["invite"].as_str().expect("an invite").to_owned();
        node.join(&invite, name).await.expect("join the desk's network");
        Self { node, dir }
    }

    /// The desk's answer to `op` about Reviewer in the group.
    async fn call(&self, op: &str, more: Value) -> Result<Value, CallError> {
        let mut args = json!({"group": "g1", "bot": "reviewer", "name": "Launch"});
        args.as_object_mut().expect("an object").extend(more.as_object().expect("an object").clone());
        let caller = Caller { agent: "lead".into(), session: String::new() };
        let mut calling = self.node.call("desk", Call::new(caller, op, args)).await?;
        match calling.next().await? {
            Frame::Done(answer) => Ok(answer),
            Frame::Chunk(_) => panic!("a group's calls answer without data"),
        }
    }

    /// How Reviewer stands with the group.
    async fn standing(&self, ask: bool) -> Value {
        self.call("group_join", json!({"ask": ask})).await.expect("the desk says")["state"].clone()
    }

    async fn turn(&self, id: &str, level: &str, text: &str) -> Result<Value, CallError> {
        let messages = json!([{"from": "user", "text": text, "asks": true}]);
        self.call("group_turn", json!({"id": id, "level": level, "messages": messages})).await
    }

    /// Asks how turn `id` stands, as its owner does, until that is as `is` says. A desk that restarts is asked again.
    async fn until(&self, id: &str, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        let mut now = Value::Null;
        let there = tokio::time::timeout(FLOW, async {
            while !is(&now) {
                match self.call("group_wait", json!({"id": id, "seen": now})).await {
                    Ok(stands) => now = stands,
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
        });
        let there = there.await.is_ok();
        assert!(there, "{what}: {now}");
        now
    }

    async fn ended(&self, id: &str) -> Value {
        self.until(id, "the turn ends", |now| now["state"] == "ended").await
    }
}

/// The desk with Reviewer, and the laptop, which is in its account.
async fn desk_and_laptop() -> (Host, String, Computer) {
    // An account needs the Codync cloud on; nothing listens there, so the desk never hears from it.
    let cloud = [("CODYNC_CLOUD", OsStr::new("on")), ("CODYNC_CLOUD_URL", OsStr::new("http://127.0.0.1:9"))];
    let mut desk = Host::start_with(&cloud).await;
    desk.call("networkCreate", json!({"name": "desk", "connector": "private"})).await;
    let reviewer = desk.able_bot("Reviewer").await;
    let laptop = Computer::join(&desk, "laptop").await;
    let key = laptop.node.id().to_string();
    // What the desk keeps of its account once the cloud listed it.
    desk.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).expect("open the desk's database");
        let kept = [("account_owner", json!({"userId": "user_1"})), ("account_network_keys", json!([key]))];
        for (name, value) in kept {
            db.execute("INSERT OR REPLACE INTO kv (k, v) VALUES (?1, ?2)", [name, &value.to_string()]).expect("saved");
        }
    })
    .await;
    common::eventually("the desk answers the laptop", FLOW, async || {
        laptop.call("group_join", json!({"ask": false})).await.is_ok()
    })
    .await;
    (desk, reviewer, laptop)
}

/// [`desk_and_laptop`] once the desk's user allowed Reviewer into the laptop's group.
async fn in_group() -> (Host, String, Computer) {
    let (desk, reviewer, laptop) = desk_and_laptop().await;
    assert_eq!(laptop.standing(true).await, "pending");
    allow(&desk, &card(&desk).await).await;
    common::eventually("Reviewer is in", FLOW, async || laptop.standing(false).await == "allowed").await;
    (desk, reviewer, laptop)
}

/// The approval card that waits on the desk.
async fn card(desk: &Host) -> Value {
    let mut card = Value::Null;
    common::eventually("a card on the desk", FLOW, async || {
        let sync = desk.snapshot().await;
        let waits = |e: &&Value| e["kind"] == "permission" && e["data"]["status"] == "pending";
        card = sync["entries"].as_array().expect("entries").iter().find(waits).cloned().unwrap_or_default();
        !card.is_null()
    })
    .await;
    card
}

async fn allow(desk: &Host, card: &Value) {
    desk.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
}

/// The group's row in the desk's list.
async fn row(desk: &Host) -> Option<Value> {
    let sync = desk.snapshot().await;
    sync["bots"].as_array().expect("bots").iter().find(|b| b["ownedBy"].is_object() && b["deleted"] != true).cloned()
}

fn script(desk: &Host, reviewer: &str, rules: &Value) {
    std::fs::write(desk.workspace(reviewer).join("script.json"), rules.to_string()).expect("write the script");
}

/// The prompts Reviewer's agent took, in its chat and every fork of it.
fn prompts(desk: &Host, reviewer: &str) -> Vec<String> {
    desk.log(reviewer, "prompts.jsonl").iter().map(|p| p.as_str().expect("a prompt").to_owned()).collect()
}

/// The card is in the chat of the bot asked, waits through a restart, and nothing runs before it is allowed; a computer
/// of the network that isn't in the account gets nowhere.
#[tokio::test]
async fn a_bot_works_for_another_computers_group_only_once_its_user_allows_it() {
    let (mut desk, reviewer, laptop) = desk_and_laptop().await;
    let stranger = Computer::join(&desk, "tablet").await;
    let refused = stranger.call("group_join", json!({"ask": true})).await.expect_err("not in the account").to_string();
    assert!(refused.contains("same Codync account"), "{refused}");
    assert!(laptop.turn("t1", "allow", "Say hi").await.is_err(), "nobody was asked");

    assert_eq!(laptop.standing(true).await, "pending");
    let asked = card(&desk).await;
    assert_eq!(asked["botId"], json!(reviewer), "in the chat of the bot that will work: {asked}");
    desk.restart(|_| {}).await;
    common::eventually("it still waits", FLOW, async || {
        laptop.call("group_join", json!({"ask": false})).await.is_ok_and(|now| now["state"] == "pending")
    })
    .await;
    assert!(laptop.turn("t1", "allow", "Say hi").await.is_err(), "nobody allowed it yet");
    assert!(row(&desk).await.is_none() && prompts(&desk, &reviewer).is_empty());

    allow(&desk, &card(&desk).await).await;
    common::eventually("Reviewer is in", FLOW, async || laptop.standing(false).await == "allowed").await;
    let group = row(&desk).await.expect("the group's row");
    assert_eq!((&group["name"], &group["members"]), (&json!("Launch"), &json!([reviewer])));
    script(&desk, &reviewer, &json!([{"when": "Say hi", "say": "Hi from the desk."}]));
    assert_eq!(laptop.turn("t1", "allow", "Say hi").await.expect("taken"), json!({"taken": true}));
    let answer = laptop.ended("t1").await;
    assert_eq!((&answer["how"], &answer["text"]), (&json!("answered"), &json!("Hi from the desk.")));
    assert!(stranger.call("group_wait", json!({"id": "t1"})).await.is_err(), "the answer is the laptop's alone");
    let export = desk.home.join("bots.zip");
    let exported = desk.call("exportBots", json!({"path": export})).await;
    assert_eq!(exported["groups"], json!(0), "the group is the laptop's to export: {exported}");
    // The desk keeps none of what was said in the group.
    let kept = desk.snapshot().await["entries"].to_string();
    assert!(!kept.contains("Say hi"), "{kept}");
}

/// The bot and this computer's rules let the laptop's agents work freely, so a turn does; one whose round is held to Ask asks the user here.
#[tokio::test]
async fn a_turn_is_held_to_the_level_its_group_asks_for() {
    let (desk, reviewer, laptop) = in_group().await;
    desk.call("updateBot", json!({"id": reviewer, "mode": "approveAll"})).await;
    let rule = json!({"fromComputer": "*", "fromAgent": "*", "toAgent": "*", "access": "allow"});
    desk.call("setNetworkRules", json!({"rules": [rule]})).await;
    // The scripted agent ends such a turn only once somebody, or its level, let it go on.
    laptop.turn("t1", "allow", "PERMISSION look at it").await.expect("taken");
    let asked = |now: &Value| now["needsYou"] == true || now["state"] == "ended";
    let freely = laptop.until("t1", "it asks or ends", asked).await;
    assert_eq!((&freely["state"], &freely["level"]), (&json!("ended"), &json!("allow")), "nobody was asked: {freely}");
    laptop.turn("t2", "ask", "PERMISSION look at it").await.expect("taken");
    laptop.until("t2", "it waits for its user", |now| now["needsYou"] == true).await;
    allow(&desk, &card(&desk).await).await;
    assert_eq!(laptop.ended("t2").await["level"], "ask");
}

/// The desk restarts in the middle of a turn: it goes on, asked for again it starts nothing twice, and answers once.
#[tokio::test]
async fn a_turn_for_another_computers_group_outlives_a_restart() {
    let (mut desk, reviewer, laptop) = in_group().await;
    let rules = json!([
        {"when": "Look at A", "hold": true, "say": "Not reached."},
        {"when": "interrupted you mid-turn", "say": "A is fine."},
    ]);
    script(&desk, &reviewer, &rules);
    laptop.turn("t1", "allow", "Look at A").await.expect("taken");
    let began = || prompts(&desk, &reviewer).iter().any(|prompt| prompt.contains("Look at A"));
    common::eventually("the turn began", FLOW, async || began()).await;
    desk.restart(|_| {}).await;
    assert_eq!(laptop.ended("t1").await["text"], "A is fine.");
    let took = prompts(&desk, &reviewer).len();
    assert_eq!(laptop.turn("t1", "allow", "Look at A").await.expect("taken"), json!({"taken": true}));
    assert_eq!(laptop.ended("t1").await["text"], "A is fine.", "the same answer");
    assert_eq!(prompts(&desk, &reviewer).len(), took, "and no other turn");
}

/// The desk's user deletes the group's row while the bot works for it: that stops, and the laptop has to ask again.
#[tokio::test]
async fn deleting_the_groups_row_ends_what_it_may_do() {
    let (desk, reviewer, laptop) = in_group().await;
    script(&desk, &reviewer, &json!([{"when": "Look at A", "hold": true, "say": "Not reached."}]));
    laptop.turn("t1", "allow", "Look at A").await.expect("taken");
    common::eventually("the turn began", FLOW, async || !prompts(&desk, &reviewer).is_empty()).await;
    let group = row(&desk).await.expect("the group's row");
    desk.call("deleteBot", json!({"botId": group["id"]})).await;
    assert!(row(&desk).await.is_none());
    assert!(laptop.call("group_wait", json!({"id": "t1"})).await.is_err());
    assert!(laptop.turn("t2", "allow", "Look at B").await.is_err());
    assert_eq!(laptop.standing(false).await, "out");
    common::eventually("what ran for it stops", FLOW, async || {
        desk.snapshot().await["bots"].as_array().expect("bots").iter().all(|b| b["status"] == "idle")
    })
    .await;
}

/// The laptop is taken out of the network while Reviewer works for its group and a card for Coder waits.
#[tokio::test]
async fn a_computer_that_leaves_the_network_takes_its_group_along() {
    let (desk, reviewer, laptop) = in_group().await;
    desk.able_bot("Coder").await;
    laptop.call("group_join", json!({"group": "g2", "bot": "coder", "ask": true})).await.expect("asked");
    let asked = card(&desk).await;
    script(&desk, &reviewer, &json!([{"when": "Look at A", "hold": true, "say": "Not reached."}]));
    laptop.turn("t1", "allow", "Look at A").await.expect("taken");
    common::eventually("the turn began", FLOW, async || !prompts(&desk, &reviewer).is_empty()).await;
    desk.call("networkRemove", json!({"computer": "laptop"})).await;
    common::eventually("the group's row goes and what ran for it stops", FLOW, async || {
        let idle = |bots: &Value| bots.as_array().expect("bots").iter().all(|b| b["status"] == "idle");
        row(&desk).await.is_none() && idle(&desk.snapshot().await["bots"])
    })
    .await;
    let sync = desk.snapshot().await;
    let card = sync["entries"].as_array().expect("entries").iter().find(|e| e["id"] == asked["id"]).expect("the card");
    assert_eq!(card["data"]["status"], "cancelled", "nothing to allow any more: {card}");
}
