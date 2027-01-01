//! A group of the laptop's with a bot of the desk's in it, both hosts in one process on a network of their own. The
//! desk's bot has no agent here: the test says what its turns come to.

use crate::agent::bot::Cmd;
use crate::api::devices::Caller;
use crate::chat::calls::context::tests::{bot, folder, hub};
use crate::chat::group::HISTORY_LINES;
use crate::chat::group::across::{Op, members, rows};
use crate::chat::rounds::{self, End};
use crate::chat::team::conversation;
use crate::hub::{BotStatus, Hub};
use crate::network::{calls, saved};
use crate::remote::own_computers;
use crate::store::rounds::{Lead, Levels, Question, Reason};
use crate::store::{BotConfig, EntryKind, Invited, Lane};
use codync_network::{Access, Agent, AgentKind, Connector, Node, Reach, Rule};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

pub(super) const REVIEWER: &str = "reviewer@desk";

pub(super) struct Two {
    pub laptop: Arc<Hub>,
    pub desk: Arc<Hub>,
    /// What the desk's Reviewer hears in its own chat.
    chat: UnboundedReceiver<Cmd>,
    pub group: String,
    root: PathBuf,
}

/// Waits until `ready` has something.
pub(super) async fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    for _ in 0..600 {
        if let Some(found) = ready() {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no {what} within 30 s");
}

fn host(node: Node, other: &str, bot: &BotConfig) -> Arc<Hub> {
    let hub = hub();
    hub.store.save_bot(bot).unwrap();
    hub.network.name_for_test(std::slice::from_ref(bot));
    saved::save(&hub.store, &[saved::Saved::new("home".into(), "home".into(), Connector::Private)]).unwrap();
    own_computers::have_for_test(&hub, &[other]);
    hub.network.join_for_test("home", node);
    calls::serve(&hub, &hub.network.slots()[0]);
    hub
}

impl Two {
    /// The laptop's group Launch, with its own bot Lead and the desk's Reviewer, whom the desk was just asked for.
    async fn new() -> Self {
        let root = std::env::temp_dir().join(format!("codync-groups-{}", uuid::Uuid::new_v4()));
        let start = async |folder: &str| Node::start(&root.join(folder), &Connector::Private).await.unwrap().0;
        let (desk, laptop) = (start("desk").await, start("laptop").await);
        desk.create("desk").unwrap();
        let reviewer = Agent {
            id: "reviewer".into(),
            name: "Reviewer".into(),
            about: "reads code".into(),
            kind: AgentKind::Codync,
        };
        desk.set_agents([(reviewer, Reach::App)]);
        laptop.set_agents([]);
        laptop.join(&desk.invite().unwrap(), "laptop").await.unwrap();
        desk.peers().await.unwrap();
        laptop.peers().await.unwrap();
        let (desk_key, laptop_key) = (desk.id().to_string(), laptop.id().to_string());
        let desk = host(desk, &laptop_key, &bot("r", "Reviewer", "/nowhere"));
        let laptop = host(laptop, &desk_key, &bot("l", "Lead", "/nowhere"));
        desk.rounds.hold();
        let chat = desk.attach_bot_for_test("r");
        let made = json!({"id": "", "name": "Launch", "kind": "group", "members": ["l"],
            "remoteMembers": [{"id": REVIEWER}]});
        let made = laptop.create_bot(serde_json::from_value(made).unwrap()).unwrap();
        Self { laptop, desk, chat, group: made["id"].as_str().unwrap().into(), root }
    }

    /// [`Self::new`], once the desk's user let Reviewer in.
    pub async fn allowed() -> Self {
        let mut two = Self::new().await;
        two.presses("allow").await;
        until("member", || two.cfg().remote(REVIEWER).cloned()).await;
        two
    }

    pub fn cfg(&self) -> BotConfig {
        self.laptop.store.bot(&self.group).unwrap().unwrap().config
    }

    /// The desk's user answers the card in Reviewer's chat.
    async fn presses(&mut self, option: &str) {
        let Some(Cmd::ShowAction { action, .. }) = self.chat.recv().await else { panic!("a card") };
        let data = json!({"action": action});
        let card = self.desk.add_entry(&Lane::main("r"), EntryKind::Notice, 1, &data).unwrap();
        crate::actions::press(&self.desk, &card, Some(option)).unwrap();
    }

    pub fn says(&self, text: &str) {
        rounds::user_says(&self.laptop, &self.cfg(), &json!({"text": text}), None).unwrap();
        rounds::user_wrote(&self.laptop, &self.cfg());
    }

    /// Reviewer's newest turn on the desk that waits.
    pub async fn turn(&self) -> Question {
        until("turn on the desk", || rounds::open_questions(&self.desk).into_iter().rfind(Question::waits)).await
    }

    /// The prompt the desk made of `turn`.
    pub fn prompt(turn: &Question) -> String {
        let Some(Lead::Words { prompt }) = &turn.lead else { panic!("its words") };
        prompt.clone()
    }

    pub fn answers(&self, turn: &Question, text: &str, held: Access) {
        let end = End::Answered { text: text.into(), held: Levels::of_others(held), shown: false };
        assert!(rounds::end(&self.desk, &turn.id, &end));
    }

    /// The entry of the group's that says `text`, once it is there.
    async fn shows(&self, text: &str) -> Value {
        let said = || self.laptop.store.history(&self.group, i64::MAX, 20).unwrap();
        let has = |data: &Value| data["text"].as_str().is_some_and(|said| said.contains(text));
        until(text, || said().into_iter().map(|e| e.data).find(has)).await
    }

    pub async fn settles(&self) {
        until("the round's end", || self.laptop.store.open_round(&self.group).unwrap().is_none().then_some(())).await;
    }

    pub async fn ends(self) {
        for hub in [&self.laptop, &self.desk] {
            for slot in hub.network.slots() {
                slot.node.shutdown().await;
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn a_bot_of_another_computer_answers_in_the_group_once_it_was_allowed_there() {
    let mut two = Two::new().await;
    until("card", || (two.cfg().remote_members[0].state == Invited::Pending).then_some(())).await;
    assert!(two.cfg().remote(REVIEWER).is_none(), "it takes no part before it is allowed");

    two.presses("allow").await;
    two.shows("Reviewer on desk takes part now.").await;
    two.says("@Reviewer is the login page safe?");
    let turn = two.turn().await;
    let prompt = Two::prompt(&turn);
    assert!(prompt.contains("is the login page safe?") && prompt.contains("- Lead"), "{prompt}");
    assert_eq!(two.laptop.group_runtime(&two.cfg()).status, BotStatus::Working);
    two.answers(&turn, "It is.", Access::Allow);
    assert_eq!(two.shows("It is.").await["author"], REVIEWER);
    two.settles().await;
    assert_eq!(two.laptop.group_runtime(&two.cfg()).status, BotStatus::Idle);
    two.ends().await;
}

#[tokio::test]
async fn it_reads_what_it_is_asked_however_much_was_said_since() {
    let two = Two::allowed().await;
    let lane = Lane::main(&two.group);
    let line = |text: &str, level: &str| {
        let data = json!({"text": text, "author": "l", "final": true, "level": level});
        two.laptop.add_entry(&lane, EntryKind::Agent, 1, &data).unwrap()
    };
    let log = line("the pasted log", "ask");
    let asked = json!({"text": "@Reviewer is it safe?",
        "replyTo": {"id": log.id, "author": "l", "text": "the pasted log"}});
    rounds::user_says(&two.laptop, &two.cfg(), &asked, None).unwrap();
    for n in 0..HISTORY_LINES {
        line(&format!("line {n}."), "allow");
    }
    rounds::user_wrote(&two.laptop, &two.cfg());

    let turn = two.turn().await;
    let prompt = Two::prompt(&turn);
    let (question, newer) = (prompt.find("is it safe?").expect(&prompt), prompt.find("line 1.").expect(&prompt));
    assert!(question < newer && prompt.contains("for_you"), "in its place: {prompt}");
    assert!(prompt.contains("line 23.") && !prompt.contains("line 0."), "the oldest gives way: {prompt}");
    assert!(prompt.contains("2 earlier ones aren't shown: search_history"), "{prompt}");
    assert_eq!(turn.level(), Access::Ask, "held by what the question quotes");
    two.ends().await;
}

#[tokio::test]
async fn what_it_says_holds_those_who_read_it() {
    let two = Two::allowed().await;
    // By the rules for the desk, as in a conversation with its bot.
    assert_eq!(conversation::level(&two.laptop, &two.cfg(), "l"), Access::Auto);
    let rule = Rule::new(Access::Allow, "*@desk", "*").unwrap();
    crate::access::set_network(&two.laptop.store, "home", &[rule]).unwrap();
    assert_eq!(conversation::level(&two.laptop, &two.cfg(), "l"), Access::Allow);

    two.says("@Reviewer look at the pasted log");
    let turn = two.turn().await;
    two.answers(&turn, "Read it.", Access::Ask);
    assert_eq!(two.shows("Read it.").await["level"], "ask", "and by what it read there");
    two.ends().await;
}

/// The desk is off, so whoever asks it waits as long as a group may.
#[tokio::test]
async fn a_group_waits_briefly_for_a_bot_unknown_here_and_for_nothing_else() {
    const WAIT: Duration = Duration::from_secs(5);
    let two = Two::new().await;
    two.desk.network.slots()[0].node.shutdown().await;
    let saves = async |method: &str, group: Value| {
        let asked = Instant::now();
        let saved = crate::api::dispatch(&two.laptop, &Caller::Local, method, group).await;
        (saved.map_or_else(|error| error.to_string(), |_| "saved".into()), asked.elapsed())
    };
    let makes = async |bot: &str| {
        let group = json!({"name": "Other", "kind": "group", "members": ["l"], "remoteMembers": [{"id": bot}]});
        saves("createBot", group).await
    };
    let edits = async |bot: &str| saves("updateBot", json!({"id": two.group, "remoteMembers": [{"id": bot}]})).await;

    let (made, took) = makes(REVIEWER).await;
    assert!(made == "saved" && took < WAIT, "the laptop knows it: {made} after {took:?}");
    let (made, edited) = tokio::join!(makes("ghost@desk"), edits("ghost@desk"));
    for (refused, took) in [made, edited] {
        assert_eq!(refused, "ghost@desk is no Codync bot");
        assert!(took >= WAIT && took < 2 * WAIT, "the desk may have made it just now: {took:?}");
    }

    // One the group has stays in it, also when a restart since made the laptop forget the desk's bots.
    let mut cfg = two.cfg();
    cfg.remote_members[0].id = "forgotten@desk".into();
    two.laptop.store.save_bot(&cfg).unwrap();
    let (edited, took) = edits("forgotten@desk").await;
    assert!(edited == "saved" && took < WAIT, "{edited} after {took:?}");

    // No answer makes one of these a bot the group can have.
    let (refused, took) = makes("ghost@dask").await;
    assert!(refused.contains("no computer called dask") && took < WAIT, "{refused} after {took:?}");
    own_computers::have_for_test(&two.laptop, &[]);
    let (refused, took) = makes(REVIEWER).await;
    assert!(refused.contains("Codync account") && took < WAIT, "{refused} after {took:?}");

    let events = two.laptop.analytics.take_events();
    let members = events.iter().filter(|event| event["event"] == "group_remote_member");
    let unknown = members.filter(|event| event["properties"]["what"] == "unknown").count();
    assert_eq!(unknown, 2, "only the groups the desk was asked for");
    two.ends().await;
}

#[tokio::test]
async fn a_declined_bot_leaves_the_group() {
    let mut two = Two::new().await;
    two.presses("deny").await;
    two.shows("isn't allowed into this group on desk").await;
    assert_eq!(two.cfg().remote_members, []);
    two.ends().await;
}

#[tokio::test]
async fn one_that_is_taken_out_leaves_on_its_computer_with_what_it_did_for_the_group() {
    let two = Two::allowed().await;
    two.says("@Reviewer hi");
    two.turn().await;
    two.laptop.update_bot(&json!({"id": two.group, "remoteMembers": []})).unwrap();
    until("row gone", || rows(&two.desk.store).unwrap().is_empty().then_some(())).await;
    until("end of its turn", || (!rounds::open_questions(&two.desk).iter().any(Question::waits)).then_some(())).await;
    two.settles().await;
    two.ends().await;
}

#[tokio::test]
async fn a_stop_in_the_group_stops_it_there_and_a_failure_shows_in_the_group() {
    let two = Two::allowed().await;
    two.says("@Reviewer dig in");
    let turn = two.turn().await;
    rounds::stop(&two.laptop, &two.group);
    let there = || two.desk.store.question(&turn.id).unwrap().unwrap();
    until("stop on the desk", || (!there().waits()).then_some(())).await;
    assert_eq!(there().reason, Some(Reason::Stopped));

    two.says("@Reviewer again");
    let turn = two.turn().await;
    assert!(rounds::end(&two.desk, &turn.id, &End::failed(Reason::Error, "out of credit")));
    two.shows("Reviewer couldn't answer here: out of credit").await;
    two.settles().await;
    two.ends().await;
}

#[tokio::test]
async fn one_whose_computer_is_away_is_passed_over_and_the_group_says_so() {
    let two = Two::allowed().await;
    two.desk.network.slots()[0].node.shutdown().await;
    two.says("@Reviewer hi");
    two.shows("Reviewer got no turn: desk is away.").await;
    two.settles().await;
    two.ends().await;
}

#[tokio::test]
async fn a_member_keeps_its_place_whatever_a_client_sends() {
    let two = Two::allowed().await;
    let sent = json!({"id": two.group, "remoteMembers": [{"id": REVIEWER, "key": "other", "state": "pending"}]});
    two.laptop.update_bot(&sent).unwrap();
    assert_ne!(two.cfg().remote(REVIEWER).expect("still there").key, "other");
    // An older app sends none of them.
    two.laptop.update_bot(&json!({"id": two.group, "members": ["l"], "name": "Launch 2"})).unwrap();
    assert!(two.cfg().remote(REVIEWER).is_some());
    let renamed = || rows(&two.desk.store).unwrap().pop().is_some_and(|row| row.name == "Launch 2");
    until("its new name on the desk", || renamed().then_some(())).await;
    two.ends().await;
}

#[tokio::test]
async fn a_group_that_asks_from_two_places_at_once_is_told_once_who_takes_part() {
    let mut two = Two::new().await;
    two.presses("allow").await;
    tokio::join!(
        members::invited(&two.laptop, &two.group, REVIEWER),
        members::invited(&two.laptop, &two.group, REVIEWER),
        members::invited(&two.laptop, &two.group, REVIEWER),
    );
    two.shows("Reviewer on desk takes part now.").await;
    two.settles().await;
    let said = two.laptop.store.history(&two.group, i64::MAX, 100).unwrap();
    let told = said.iter().filter(|entry| entry.data.to_string().contains("takes part now")).count();
    assert_eq!(told, 1);
    two.ends().await;
}

#[tokio::test]
async fn one_whose_computer_left_the_account_leaves_the_group_and_is_told_nothing_more() {
    let two = Two::allowed().await;
    two.says("@Reviewer hi");
    two.turn().await;
    let member = two.cfg().remote_members[0].clone();
    own_computers::have_for_test(&two.laptop, &[]);
    two.shows("Reviewer was taken out: desk left your account or the network.").await;
    assert_eq!(two.cfg().remote_members, []);
    two.settles().await;
    assert!(members::call(&two.laptop, &member, Op::Wait, json!({})).await.is_err());
    let other = json!({"id": "", "name": "Other", "kind": "group", "members": ["l"],
        "remoteMembers": [{"id": REVIEWER}]});
    let refused = two.laptop.create_bot(serde_json::from_value(other).unwrap()).unwrap_err().to_string();
    assert!(refused.contains("Codync account"), "{refused}");
    two.ends().await;
}

#[tokio::test]
async fn a_member_stays_while_the_cloud_is_only_switched_off_here() {
    let two = Two::allowed().await;
    two.laptop.store.kv_set("cloud_enabled", "false").unwrap();
    assert!(!own_computers::is_own(&two.laptop, &two.cfg().remote_members[0].key), "in no account for now");
    // As a rename of the group, or a turn the desk refused, asks.
    assert!(!members::invited(&two.laptop, &two.group, REVIEWER).await);
    assert!(two.cfg().remote(REVIEWER).is_some(), "the desk is still the user's");
    two.ends().await;
}

#[tokio::test]
async fn a_member_stays_while_the_cloud_is_only_switched_off_there() {
    let mut two = Two::new().await;
    two.desk.store.kv_set("cloud_enabled", "false").unwrap();
    assert!(members::invited(&two.laptop, &two.group, REVIEWER).await, "its card still waits");
    assert_eq!(two.cfg().remote_members.len(), 1, "not let in yet, and not out");
    two.desk.store.kv_set("cloud_enabled", "true").unwrap();
    two.presses("allow").await;
    until("member", || two.cfg().remote(REVIEWER).cloned()).await;

    two.desk.store.kv_set("cloud_enabled", "false").unwrap();
    two.says("@Reviewer hi");
    two.shows("Reviewer couldn't answer here").await;
    two.settles().await;
    assert!(!members::invited(&two.laptop, &two.group, REVIEWER).await);
    assert!(two.cfg().remote(REVIEWER).is_some(), "the laptop is still the desk's user's");

    two.desk.store.kv_set("cloud_enabled", "true").unwrap();
    two.says("@Reviewer and now?");
    let turn = two.turn().await;
    two.answers(&turn, "Here again.", Access::Allow);
    two.shows("Here again.").await;
    two.ends().await;
}

#[tokio::test]
async fn a_bot_that_is_no_group_has_no_members_whatever_a_client_sends() {
    let hub = hub();
    hub.store.save_bot(&bot("l", "Lead", &folder())).unwrap();
    let sent = json!([{"id": REVIEWER, "key": "other", "state": "allowed"}]);
    hub.update_bot(&json!({"id": "l", "remoteMembers": sent})).unwrap();
    assert_eq!(hub.store.bot("l").unwrap().unwrap().config.remote_members, []);
}
