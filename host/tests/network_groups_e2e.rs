//! A group with a bot of another of the user's computers (docs/features/groups-across-computers.md): two real
//! hosts on this machine in one network and one account, with scripted agents. The laptop owns the group; the desk's
//! Reviewer is let in there, works there and answers in the group, also when either host restarts meanwhile.

use base64::Engine as _;
use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

const FLOW: Duration = Duration::from_mins(1);
const REVIEWER: &str = "reviewer@desk";

/// The laptop with Ada, the desk with Reviewer, and the laptop's group of both.
struct Two {
    laptop: Host,
    desk: Host,
    ada: String,
    reviewer: String,
    group: String,
}

/// The key a host goes by in its first network.
fn key(home: &Path, network: &str) -> String {
    let secret = std::fs::read(home.join(network).join("secret.key")).expect("the host's network key");
    let secret = ed25519_dalek::SigningKey::from_bytes(&secret.try_into().expect("32 bytes"));
    let key = secret.verifying_key().to_bytes();
    // It reads as the hex of its 32 bytes, which a UUID writes 16 of.
    key.chunks(16).map(|half| uuid::Uuid::from_slice(half).expect("16 bytes").simple().to_string()).collect()
}

/// The id of a host's first network, which is its folder.
async fn network(host: &Host) -> String {
    let status = host.call("networkStatus", json!({})).await;
    status["networks"][0]["id"].as_str().expect("id is a string").to_owned()
}

/// Puts the host with data in `home` in an account whose other computer has the key `other`, as the cloud would.
fn sign_in(home: &Path, other: &str) {
    let db = rusqlite::Connection::open(home.join("codync.db")).expect("open the host's database");
    let kept = [("account_owner", json!({"userId": "user_1"})), ("account_network_keys", json!([other]))];
    for (name, value) in kept {
        db.execute("INSERT OR REPLACE INTO kv (k, v) VALUES (?1, ?2)", [name, &value.to_string()]).expect("saved");
    }
}

impl Two {
    /// Both in one account, and the group with Reviewer, whom the desk's user hasn't let in yet.
    async fn asked() -> Self {
        // An account needs the Codync cloud on; nothing listens there, so neither host ever hears from it.
        let cloud = [("CODYNC_CLOUD", OsStr::new("on")), ("CODYNC_CLOUD_URL", OsStr::new("http://127.0.0.1:9"))];
        let (mut desk, mut laptop) = (Host::start_with(&cloud).await, Host::start_with(&cloud).await);
        desk.call("networkCreate", json!({"name": "desk", "connector": "private"})).await;
        let invite = desk.call("networkInvite", json!({})).await["invite"].clone();
        laptop.call("networkJoin", json!({"invite": invite, "name": "laptop", "connector": "private"})).await;
        let keys = (key(&desk.home, &network(&desk).await), key(&laptop.home, &network(&laptop).await));
        desk.restart(|home| sign_in(home, &keys.1)).await;
        laptop.restart(|home| sign_in(home, &keys.0)).await;
        let reviewer = desk.able_bot("Reviewer").await;
        let ada = laptop.able_bot("Ada").await;
        meet(&laptop, "desk", "reviewer").await;
        let group = json!({"name": "Crew", "kind": "group", "members": [ada], "remoteMembers": [{"id": REVIEWER}]});
        let group = laptop.call("createBot", group).await["bot"]["id"].as_str().expect("an id").to_owned();
        Self { laptop, desk, ada, reviewer, group }
    }

    /// The group once the desk's user let Reviewer in.
    async fn new() -> Self {
        let two = Self::asked().await;
        let card = two.card().await;
        assert_eq!(card["botId"], json!(two.reviewer), "asked in the chat of the bot that will work: {card}");
        two.desk.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
        two.notes("Reviewer on desk takes part now.").await;
        two
    }

    /// The approval card that waits on the desk.
    async fn card(&self) -> Value {
        let mut card = Value::Null;
        common::eventually("a card on the desk", FLOW, async || {
            let sync = self.desk.snapshot().await;
            let entries = sync["entries"].as_array().expect("entries is a list");
            let waits = |e: &&Value| e["kind"] == "permission" && e["data"]["status"] == "pending";
            card = entries.iter().find(waits).cloned().unwrap_or_default();
            !card.is_null()
        })
        .await;
        card
    }

    async fn say(&self, text: &str) {
        self.laptop.call("send", json!({"botId": self.group, "text": text})).await;
    }

    async fn entries(&self) -> Vec<Value> {
        let history = self.laptop.call("history", json!({"botId": self.group})).await;
        history["entries"].as_array().expect("entries is a list").clone()
    }

    /// Who said what in the group so far, by name.
    async fn said(&self) -> Vec<(String, String)> {
        let entries = self.entries().await;
        let finals = entries.iter().filter(|e| e["kind"] == "agent" && e["data"]["final"] == true);
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        finals
            .map(|e| {
                let author = text(&e["data"]["author"]);
                (if author == self.ada { "Ada".into() } else { author }, text(&e["data"]["text"]))
            })
            .collect()
    }

    /// Waits until `who` said `text` in the group.
    async fn hears(&self, who: &str, text: &str) {
        let wanted = (who.to_owned(), text.to_owned());
        let heard = tokio::time::timeout(FLOW, async {
            while !self.said().await.contains(&wanted) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
        assert!(
            heard.await.is_ok(),
            "{who} never said {text:?}: {:#?} {:#?} {:#?}",
            self.entries().await,
            prompts(&self.desk, &self.reviewer),
            self.desk.log(&self.reviewer, "calls.jsonl")
        );
    }

    /// Waits for the group's line that says `text`.
    async fn notes(&self, text: &str) {
        let is = |e: &Value| e["kind"] == "notice" && e["data"]["text"] == text;
        common::eventually(text, FLOW, async || self.entries().await.iter().any(is)).await;
    }

    /// Waits until the group shows Reviewer as `is` says.
    async fn answering(&self, what: &str, is: impl Fn(&Value) -> bool) {
        common::eventually(what, FLOW, async || {
            let sync = self.laptop.snapshot().await;
            common::bot(&sync, &self.group)["answering"].as_array().is_some_and(|sides| sides.iter().any(&is))
        })
        .await;
    }

    /// The desk's row of the group.
    async fn row(&self) -> String {
        self.reach("here").await;
        let sync = self.desk.snapshot().await;
        let bots = sync["bots"].as_array().expect("bots is a list");
        let row = bots.iter().find(|bot| bot["ownedBy"].is_object()).expect("the group's row");
        row["id"].as_str().expect("an id").to_owned()
    }

    /// Waits until the desk's row says the laptop is as `reach` says.
    async fn reach(&self, reach: &str) {
        common::eventually(reach, FLOW, async || {
            let sync = self.desk.snapshot().await;
            sync["bots"].as_array().is_some_and(|bots| bots.iter().any(|bot| bot["ownedBy"]["reach"] == reach))
        })
        .await;
    }

    /// Every round of the group is over, and nobody is shown at work.
    async fn settles(&self) {
        common::eventually("the group settles", FLOW, async || {
            let sync = self.laptop.snapshot().await;
            let row = common::bot(&sync, &self.group);
            row["status"] != "working" && row["answering"].as_array().is_none_or(Vec::is_empty)
        })
        .await;
    }
}

/// `host` has listed the bot `agent` of `computer`.
async fn meet(host: &Host, computer: &str, agent: &str) {
    common::eventually("the computers know each other", FLOW, async || {
        let peers = host.call("networkPeers", json!({})).await.to_string();
        peers.contains(&format!("\"{computer}\"")) && peers.contains(&format!("\"{agent}\""))
    })
    .await;
}

/// What `bot`'s agent does on the prompts that hold given words (`script.json`).
fn script(host: &Host, bot: &str, rules: &Value) {
    std::fs::write(host.workspace(bot).join("script.json"), rules.to_string()).expect("write the script");
}

/// The prompts `bot`'s agent took, in its chat and every fork of it.
fn prompts(host: &Host, bot: &str) -> Vec<String> {
    host.log(bot, "prompts.jsonl").iter().map(|p| p.as_str().expect("a prompt").to_owned()).collect()
}

/// The call that asks `to` something.
fn asks(to: &str, text: &str) -> Value {
    json!(["chat", "send_message", {"to": format!("bot:{to}"), "text": text}])
}

/// It works on its own computer, whose user approves what it does there; the group shows who waits for that and where,
/// and then its answer.
#[tokio::test]
async fn a_bot_of_another_computer_answers_in_the_group() {
    let two = Two::new().await;
    script(&two.desk, &two.reviewer, &json!([{"when": "Say hi", "say": "Hi from the desk."}]));
    two.say("@Reviewer Say hi").await;
    two.hears(REVIEWER, "Hi from the desk.").await;
    two.settles().await;
    assert!(prompts(&two.laptop, &two.ada).is_empty(), "nobody else is woken");

    two.say("@reviewer@desk PERMISSION look at it").await;
    let card = two.card().await;
    assert_ne!(card["botId"], json!(two.reviewer), "its own chat has none of the group's work");
    let waits = |side: &Value| side["needsYou"] == true && side["activity"] == "Waiting for your approval on desk";
    two.answering("the group shows who waits, and where", waits).await;
    assert!(!two.entries().await.iter().any(|e| e["kind"] == "permission"), "the card stays on the desk");
    two.desk.call("respondPermission", json!({"entryId": card["id"], "optionId": "allow"})).await;
    two.hears(REVIEWER, "reply: group").await;
    two.settles().await;
    // The desk shows the group as the laptop has it, from the laptop alone: its database has nothing said there.
    let sync = two.desk.snapshot().await;
    let bots = sync["bots"].as_array().expect("bots is a list");
    let row = bots.iter().find(|bot| bot["ownedBy"]["computer"] == "laptop").expect("the group's row");
    assert_eq!((&row["name"], &row["ownedBy"]["reach"]), (&json!("Crew"), &json!("here")));
    let history = two.desk.call("history", json!({"botId": row["id"]})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let said: Vec<&str> =
        entries.iter().filter(|e| e["kind"] != "notice").filter_map(|e| e["data"]["text"].as_str()).collect();
    let all = ["@Reviewer Say hi", "Hi from the desk.", "@reviewer@desk PERMISSION look at it", "reply: group"];
    assert_eq!(said, all);
    let db = rusqlite::Connection::open(two.desk.home.join("codync.db")).expect("open the desk's database");
    let kept = "SELECT COUNT(*) FROM entries WHERE data LIKE '%Say hi%' OR data LIKE '%look at it%'";
    assert_eq!(db.query_row(kept, [], |row| row.get::<_, i64>(0)).expect("read it"), 0);
}

/// A member asks the one on the other computer, whose answer it reads before it answers the user.
#[tokio::test]
async fn a_member_asks_the_one_on_another_computer() {
    let two = Two::new().await;
    let ask = asks(REVIEWER, "Is it safe?");
    script(
        &two.laptop,
        &two.ada,
        &json!([
            {"when": "Can we ship?", "calls": [ask], "say": "I asked Reviewer."},
            {"when": "Safe, I looked.", "say": "Yes, ship it."},
        ]),
    );
    script(&two.desk, &two.reviewer, &json!([{"when": "Is it safe?", "say": "Safe, I looked."}]));
    two.say("@Ada Can we ship?").await;
    two.hears("Ada", "Yes, ship it.").await;
    two.settles().await;
    let said: Vec<String> = two.said().await.into_iter().map(|(who, text)| format!("{who}: {text}")).collect();
    let all = ["Ada: I asked Reviewer.", "Ada: Is it safe?", "reviewer@desk: Safe, I looked.", "Ada: Yes, ship it."];
    assert!(said.len() == 4 && all.iter().all(|line| said.contains(&(*line).to_owned())), "{said:?}");
}

/// Two are tagged: the last one tagged speaks after the other, with its answer.
#[tokio::test]
async fn the_last_one_tagged_speaks_last_wherever_it_is() {
    let two = Two::new().await;
    script(&two.laptop, &two.ada, &json!([{"when": "What is left?", "say": "Only the tests."}]));
    script(&two.desk, &two.reviewer, &json!([{"when": ["speak last", "Only the tests."], "say": "So: the tests."}]));
    two.say("@Ada @Reviewer What is left?").await;
    two.hears(REVIEWER, "So: the tests.").await;
    two.settles().await;
}

/// Either host restarts while the bot works: it answers once, all the same.
#[tokio::test]
async fn a_turn_on_another_computer_outlives_a_restart_of_either() {
    let mut two = Two::new().await;
    let rules = json!([
        {"when": "Look at A", "hold": true, "say": "A is fine."},
        {"when": "Look at B", "hold": true, "say": "B is not reached."},
        {"when": "interrupted you mid-turn", "say": "B is fine."},
    ]);
    script(&two.desk, &two.reviewer, &rules);
    two.say("@Reviewer Look at A").await;
    two.answering("Reviewer works", |side| side["working"] == true).await;
    two.laptop.restart(|_| {}).await;
    std::fs::write(two.desk.workspace(&two.reviewer).join("release"), "").expect("let it go on");
    two.hears(REVIEWER, "A is fine.").await;
    two.settles().await;

    std::fs::remove_file(two.desk.workspace(&two.reviewer).join("release")).expect("hold it");
    two.say("@Reviewer Look at B").await;
    let began = || prompts(&two.desk, &two.reviewer).iter().any(|prompt| prompt.contains("Look at B"));
    common::eventually("the second turn began", FLOW, async || began()).await;
    two.desk.restart(|_| {}).await;
    two.hears(REVIEWER, "B is fine.").await;
    two.settles().await;
    let texts: Vec<String> = two.said().await.into_iter().map(|(_, text)| text).collect();
    assert_eq!(texts, ["A is fine.", "B is fine."], "each once");
}

/// Its computer is off: the group goes on without it and says so.
#[tokio::test]
async fn a_group_goes_on_without_a_computer_that_is_off() {
    let mut two = Two::new().await;
    two.desk.crash();
    script(&two.laptop, &two.ada, &json!([{"when": "Anyone?", "say": "I am here."}]));
    two.say("@Reviewer @Ada Anyone?").await;
    two.notes("Reviewer got no turn: desk is away.").await;
    two.hears("Ada", "I am here.").await;
    two.settles().await;
}

/// Reach from anywhere is switched off on the group's computer, which is in no account meanwhile: the bot hears nothing,
/// stays in the group whatever is done there, and answers once it is on again.
#[tokio::test]
async fn a_bot_stays_in_the_group_while_the_cloud_is_switched_off() {
    let two = Two::new().await;
    script(&two.desk, &two.reviewer, &json!([{"when": "Back?", "say": "Back again."}]));
    two.laptop.call("setCloud", json!({"enabled": false})).await;
    two.laptop.call("updateBot", json!({"id": two.group, "name": "Crew 2"})).await;
    two.say("@Reviewer Anyone?").await;
    let why = "Only computers in your Codync account can share a group: sign in to the same account on both.";
    two.notes(&format!("Reviewer couldn't answer here: {why}")).await;
    two.settles().await;
    assert_eq!(prompts(&two.desk, &two.reviewer), [""; 0]);

    two.laptop.call("setCloud", json!({"enabled": true})).await;
    two.say("@Reviewer Back?").await;
    two.hears(REVIEWER, "Back again.").await;
    two.settles().await;
}

/// An app that reaches both computers offers a bot the moment it is made, before the laptop has heard of it.
#[tokio::test]
async fn a_bot_just_made_on_another_computer_can_be_in_a_new_group() {
    let two = Two::asked().await;
    two.desk.able_bot("Writer").await;
    let others = json!([{"id": "writer@desk"}]);
    let group = json!({"name": "Desk", "kind": "group", "members": [two.ada], "remoteMembers": others});
    let made = two.laptop.call("createBot", group).await;
    assert_eq!(made["bot"]["remoteMembers"][0]["name"], "Writer", "{made}");
}

#[tokio::test]
async fn a_bot_just_made_on_another_computer_can_be_added_to_a_group() {
    let two = Two::asked().await;
    two.desk.able_bot("Writer").await;
    let others = json!([{"id": REVIEWER}, {"id": "writer@desk"}]);
    let saved = two.laptop.call("updateBot", json!({"id": two.group, "remoteMembers": others})).await;
    assert_eq!(saved["bot"]["remoteMembers"][1]["name"], "Writer", "{saved}");
}

/// The desk is off, and the laptop restarts meanwhile: it lists the desk's bot all the same, as away, and a new group
/// takes it in.
#[tokio::test]
async fn a_host_that_restarts_still_offers_the_bots_of_a_computer_that_is_off() {
    let mut two = Two::asked().await;
    two.desk.crash();
    two.laptop.restart(|_| {}).await;
    let offered = two.laptop.call("groupBots", json!({})).await;
    let mut bots = offered["bots"].as_array().expect("bots is a list").iter();
    let listed = bots.find(|bot| bot["id"] == REVIEWER).expect("the form lists it");
    assert_eq!((&listed["name"], &listed["online"]), (&json!("Reviewer"), &json!(false)));
    let group = json!({"name": "Later", "kind": "group", "members": [two.ada], "remoteMembers": [{"id": REVIEWER}]});
    let made = two.laptop.call("createBot", group).await;
    assert_eq!(made["bot"]["remoteMembers"][0]["name"], "Reviewer", "{made}");
}

/// The desk's user declines: the bot is out of the group again, and heard nothing said there.
#[tokio::test]
async fn a_bot_whose_user_declines_is_taken_out() {
    let two = Two::asked().await;
    let offered = two.laptop.call("groupBots", json!({})).await;
    let mut bots = offered["bots"].as_array().expect("bots is a list").iter();
    let listed = bots.find(|bot| bot["id"] == REVIEWER).expect("the editor lists it");
    assert_eq!((&listed["name"], &listed["computer"]), (&json!("Reviewer"), &json!("desk")));
    assert_eq!((&listed["online"], &listed["cloud"]), (&json!(true), &json!(false)));
    let card = two.card().await;
    two.desk.call("respondPermission", json!({"entryId": card["id"], "optionId": "deny"})).await;
    two.notes("Reviewer isn't allowed into this group on desk, so it was taken out.").await;
    let sync = two.laptop.snapshot().await;
    let members = &common::bot(&sync, &two.group)["remoteMembers"];
    assert!(members.as_array().is_none_or(Vec::is_empty), "{members}");
    assert_eq!(prompts(&two.desk, &two.reviewer), [""; 0]);
}

/// An app that reaches both computers makes a group on either: each says which of its own bots an address names, and the
/// address may have the network's name in it.
#[tokio::test]
async fn an_app_that_reaches_both_computers_names_a_bot_for_the_other() {
    let two = Two::asked().await;
    let bot_named = async |host: &Host, mine: bool, name: &str| -> Value {
        let status = host.call("networkStatus", json!({})).await;
        let rows = status["networks"][0]["computers"].as_array().expect("computers is a list");
        let rows = rows.iter().filter(|row| row["me"] == mine);
        let mut agents = rows.flat_map(|row| row["agents"].as_array().expect("agents is a list"));
        agents.find(|agent| agent["id"] == name).expect("the bot is offered")["bot"].clone()
    };
    assert_eq!(bot_named(&two.desk, true, "reviewer").await, json!(two.reviewer));
    assert_eq!(bot_named(&two.laptop, false, "reviewer").await, Value::Null, "another computer's ids stay there");

    // The laptop has a Reviewer of its own, which goes by the same name there.
    let own = two.laptop.able_bot("Reviewer").await;
    let status = two.laptop.call("networkStatus", json!({})).await;
    let whole = format!("{REVIEWER}.{}", status["networks"][0]["name"].as_str().expect("the network has a name"));
    let group =
        json!({"name": "Both", "kind": "group", "members": [own], "remoteMembers": [{"id": whole}, {"id": REVIEWER}]});
    let group = two.laptop.call("createBot", group).await["bot"].clone();
    let members = |group: &Value| -> Vec<Value> {
        group["remoteMembers"].as_array().expect("a list").iter().map(|member| member["id"].clone()).collect()
    };
    assert_eq!((&group["members"], members(&group)), (&json!([own]), vec![json!(REVIEWER)]));
    let again = json!({"id": group["id"], "remoteMembers": [{"id": whole}]});
    let again = two.laptop.call("updateBot", again).await["bot"].clone();
    assert_eq!(members(&again), [json!(REVIEWER)], "it is the member it was");
}

/// What is written on the desk while the laptop is off waits there, also when the desk restarts, and goes to the group in
/// order once the laptop is back: the user's words as theirs, the bot's as its own.
#[tokio::test]
async fn what_is_written_on_another_computer_waits_for_the_group_and_is_answered_there() {
    let mut two = Two::new().await;
    script(&two.laptop, &two.ada, &json!([{"when": "Anyone home?", "say": "Back again."}]));
    let row = two.row().await;
    let tells = json!(["chat", "send_message", {"to": format!("group:{row}"), "text": "The build is green."}]);
    let rules = json!([
        {"when": "Is the login safe?", "say": "It is."},
        {"when": "Tell the group", "calls": [tells], "say": "Told them."},
    ]);
    script(&two.desk, &two.reviewer, &rules);
    two.desk.call("send", json!({"botId": row, "text": "@Reviewer Is the login safe?"})).await;
    two.hears(REVIEWER, "It is.").await;
    two.settles().await;

    two.laptop.crash();
    two.reach("away").await;
    two.desk.call("send", json!({"botId": row, "text": "First of all"})).await;
    two.desk.reply(&two.reviewer, "Tell the group").await;
    let calls = two.desk.log(&two.reviewer, "calls.jsonl");
    assert!(calls[0].to_string().contains("laptop is away"), "it knows that this waits: {calls:?}");
    two.desk.call("send", json!({"botId": row, "text": "@Ada Anyone home?"})).await;
    two.desk.restart(|_| {}).await;
    two.reach("away").await;
    let waits = two.desk.call("history", json!({"botId": row})).await["entries"].clone();
    let texts = |entries: &Value| -> Vec<String> {
        let all = entries.as_array().expect("entries is a list").iter();
        all.filter(|e| e["kind"] != "notice").map(|e| e["data"]["text"].as_str().expect("words").to_owned()).collect()
    };
    let written = ["First of all", "The build is green.", "@Ada Anyone home?"];
    assert_eq!(texts(&waits), written);

    two.laptop.restart(|_| {}).await;
    two.hears("Ada", "Back again.").await;
    let all = texts(&json!(two.entries().await));
    let places: Vec<_> = written.iter().map(|text| all.iter().position(|said| said == text)).collect();
    assert!(places.iter().all(Option::is_some) && places.is_sorted(), "{all:?}");
    assert!(two.said().await.contains(&(REVIEWER.to_owned(), "The build is green.".to_owned())));
    two.reach("here").await;
    let kept = rusqlite::Connection::open(two.desk.home.join("codync.db")).expect("open the desk's database");
    let left = "SELECT COUNT(*) FROM entries WHERE json_extract(data, '$.waitsFor') IS NOT NULL
        AND json_extract(data, '$.removed') IS NULL";
    assert_eq!(kept.query_row(left, [], |row| row.get::<_, i64>(0)).expect("read it"), 0);
}

/// Work the bot hands out goes on after its turn: the group goes on meanwhile, and hears what came of it.
#[tokio::test]
async fn work_it_hands_out_is_told_in_the_group_once_it_is_done() {
    let two = Two::new().await;
    // Under a stricter rule a turn for another computer hands out no work.
    let free = json!({"fromComputer": "laptop", "fromAgent": "*", "toAgent": "*", "access": "allow"});
    two.desk.call("setNetworkRules", json!({"rules": [free]})).await;
    let task = json!(["chat", "add_task", {"title": "Dig", "brief": "with a spade"}]);
    script(
        &two.desk,
        &two.reviewer,
        &json!([
            {"when": "DIG for gold", "calls": [task], "say": "On it"},
            {"when": "<task_brief", "hold": true, "say": "three nuggets"},
            {"when": "three nuggets", "say": "Dug three nuggets"},
        ]),
    );
    two.say("@Reviewer DIG for gold").await;
    two.hears(REVIEWER, "On it").await;
    two.settles().await;
    std::fs::write(two.desk.workspace(&two.reviewer).join("release"), "").expect("let it go on");
    two.hears(REVIEWER, "Dug three nuggets").await;
    two.settles().await;
    let texts: Vec<String> = two.said().await.into_iter().map(|(_, text)| text).collect();
    assert_eq!(texts, ["On it", "Dug three nuggets"], "each once");
}

/// A file the user sends in the group is there for the bot on the other computer, which shares one back.
#[tokio::test]
async fn files_go_both_ways() {
    let two = Two::new().await;
    let shares = json!(["chat", "send_file", {"path": "answer.txt"}]);
    script(
        &two.desk,
        &two.reviewer,
        &json!([{"when": ["Read this", "notes.txt"], "calls": [shares], "say": "Read, and here is mine."}]),
    );
    std::fs::write(two.desk.workspace(&two.reviewer).join("answer.txt"), "forty-two").expect("write the file");
    let id = uuid::Uuid::new_v4().to_string();
    let data = base64::engine::general_purpose::STANDARD.encode("the notes");
    let upload =
        json!({"botId": two.group, "uploadId": id, "name": "notes.txt", "offset": 0, "data": data, "done": true});
    two.laptop.call("upload", upload).await;
    let text = "@Reviewer Read this";
    two.laptop.call("send", json!({"botId": two.group, "text": text, "attachments": [id]})).await;
    two.hears(REVIEWER, "Read, and here is mine.").await;
    two.settles().await;
    let prompt = prompts(&two.desk, &two.reviewer).pop().expect("a turn");
    let path = prompt.lines().find_map(|line| line.strip_prefix("- ").filter(|path| path.ends_with("notes.txt")));
    let path = path.unwrap_or_else(|| panic!("no path of the file: {prompt}"));
    assert_eq!(std::fs::read_to_string(path).expect("the file on the desk"), "the notes");

    // On the laptop, and through it on the desk.
    let row = two.row().await;
    for (host, chat) in [(&two.laptop, &two.group), (&two.desk, &row)] {
        let entries = host.call("history", json!({"botId": chat})).await["entries"].clone();
        let entries = entries.as_array().expect("entries is a list");
        let at = entries.iter().position(|e| e["data"]["files"].is_array()).expect("the shared file");
        let entry = &entries[at];
        assert!(entries[at + 1..].iter().any(|e| e["data"]["text"] == "Read, and here is mine."), "before the answer");
        let file = &entry["data"]["files"][0];
        assert_eq!(file["name"], "answer.txt");
        let read = json!({"entryId": entry["id"], "fileId": file["id"], "offset": 0});
        let data = host.call("readFile", read).await["data"].as_str().expect("data").to_owned();
        let data = base64::engine::general_purpose::STANDARD.decode(data).expect("base64");
        assert_eq!(data, b"forty-two");
    }
}

/// A turn that only shares a file or speaks has said all it says there: the group has each once, the voice note as one.
#[tokio::test]
async fn a_file_or_a_voice_note_alone_is_in_the_group_once() {
    let two = Two::new().await;
    let shares = json!(["chat", "send_file", {"path": "answer.txt"}]);
    let speaks = json!(["chat", "send_file", {"path": "note.m4a", "text": "All is well."}]);
    let rules = json!([{"when": "Send it", "calls": [shares], "say": ""}, {"when": "Tell me", "calls": [speaks]}]);
    script(&two.desk, &two.reviewer, &rules);
    let workspace = two.desk.workspace(&two.reviewer);
    std::fs::write(workspace.join("answer.txt"), "forty-two").expect("write the file");
    std::fs::write(workspace.join("note.m4a"), b"\0\0\0\x18ftypM4A voice").expect("write the voice note");
    for (asked, says) in [("@Reviewer Send it", "answer.txt (9 bytes)"), ("@Reviewer Tell me", "All is well.")] {
        two.say(asked).await;
        two.hears(REVIEWER, says).await;
        two.settles().await;
    }
    let entries = two.entries().await;
    let said: Vec<_> = entries.iter().filter(|e| e["kind"] == "agent").map(|e| &e["data"]).collect();
    let has = |data: &&Value| (data["files"][0]["name"].clone(), data["voiceNote"] == true);
    let all = [(json!("answer.txt"), false), (json!("note.m4a"), true)];
    assert_eq!(said.iter().map(has).collect::<Vec<_>>(), all, "{said:#?}");
}
