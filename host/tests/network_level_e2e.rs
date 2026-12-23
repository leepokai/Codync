//! What an asker on another computer hears when the answer's level can't go with it: a real host in one network with the
//! test's own node, called laptop.

use codync_network::{Access, Address, Agent, AgentKind, Connector, Letter, Message, Node, Reach, Rule, Sent};
use common::host::Host;
use serde_json::json;
use std::{path::PathBuf, time::Duration};
use tokio::sync::mpsc::Receiver;

struct Laptop {
    node: Node,
    inbox: Receiver<Message>,
    dir: PathBuf,
    /// How its lead is reached; its helper is a Codync bot.
    lead: Reach,
}

impl Drop for Laptop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Laptop {
    async fn start(lead: Reach) -> Self {
        let dir = std::env::temp_dir().join(format!("codync-level-e2e-{}", uuid::Uuid::new_v4()));
        let (node, inbox) = Node::start(&dir, &Connector::Private).await.expect("start the laptop's node");
        Self { node, inbox, dir, lead }
    }

    fn offer(&self) {
        let agent = |id: &str| Agent { id: id.into(), name: id.into(), about: String::new(), kind: AgentKind::Codync };
        self.node.set_agents([(agent("lead"), self.lead.clone()), (agent("helper"), Reach::App)]);
    }

    /// It joins `desk`'s network, and the desk has heard what it offers.
    async fn join(&self, desk: &Host) {
        self.offer();
        desk.call("networkCreate", json!({"name": "desk", "connector": "private"})).await;
        let invite = desk.call("networkInvite", json!({})).await;
        self.node.join(invite["invite"].as_str().expect("an invite"), "laptop").await.expect("join the desk's network");
        common::eventually("the desk heard what the laptop offers", Duration::from_secs(20), async || {
            let peers = desk.call("networkPeers", json!({})).await;
            peers.to_string().contains("helper")
        })
        .await;
    }

    /// It starts again on the same data, and no longer knows what its agents asked.
    async fn restart(&mut self) {
        self.node.shutdown().await;
        let (node, inbox) = Node::start(&self.dir, &Connector::Private).await.expect("start the laptop's node again");
        (self.node, self.inbox) = (node, inbox);
    }

    async fn send(&self, letter: Letter) {
        assert_eq!(self.node.send(letter).await.expect("the desk takes it"), Sent::Delivered);
    }

    /// The lead asks the desk's reviewer.
    async fn ask(&self, message: &str) {
        self.send(Letter::new("lead", "reviewer@desk".parse::<Address>().expect("an address"), message)).await;
    }

    async fn next(&mut self) -> Message {
        let next = tokio::time::timeout(Duration::from_secs(40), self.inbox.recv()).await;
        next.expect("a letter from the desk").expect("the laptop's node runs")
    }

    /// The answer the lead gets: how it ended, the level it carries and what it says.
    async fn answer(&mut self) -> (String, Access, String) {
        let answer = self.next().await;
        assert_eq!((answer.to.as_str(), answer.reply_to.is_some()), ("lead", true), "{answer:?}");
        let ended = answer.meta.as_ref().and_then(|meta| meta["codync"].as_str()).expect("how it ended");
        (ended.to_owned(), answer.level, answer.body)
    }

    /// The lead asks the reviewer, which asks the helper on the way: what the helper gets, once the turn that asked it is
    /// over, as before an answer that takes a while.
    async fn ask_by_the_helper(&mut self, desk: &Host) -> Message {
        self.ask("DELEGATE helper@laptop hi").await;
        let asked = self.next().await;
        assert_eq!((asked.to.as_str(), asked.body.as_str(), asked.level), ("helper", "hi", Access::Allow));
        common::eventually("the reviewer's turn ended", Duration::from_secs(20), async || {
            desk.snapshot().await["bots"].as_array().expect("bots").iter().all(|b| b["status"] == "idle")
        })
        .await;
        asked
    }

    /// The helper answers `asked`, and the lead hears why it gets none of that: the reason.
    async fn hear_why(&mut self, asked: Message) -> String {
        self.send(Letter::new("helper", asked.from, "the helper's words").reply_to(asked.id)).await;
        let (ended, level, said) = self.answer().await;
        assert_eq!((ended.as_str(), level), ("failed", Access::Allow), "{said}");
        assert!(said.starts_with("Couldn't pass the answer on"), "{said}");
        assert!(!said.contains("the helper's words"), "none of what it can't take: {said}");
        said
    }
}

/// A desk whose Reviewer can work at every level.
async fn desk() -> Host {
    let desk = Host::start().await;
    let bot = desk.fixture_bot("Reviewer", "team_agent.py", "").await;
    let modes = [json!({"id": "bypassPermissions", "name": "Bypass"}), json!({"id": "default", "name": "Default"})];
    let listed = json!({"modes": {"currentModeId": "bypassPermissions", "availableModes": modes}});
    std::fs::write(desk.workspace(&bot).join("modes.json"), listed.to_string()).expect("write the agent's modes");
    desk
}

/// The desk lets the laptop's lead work freely and holds its helper at Ask.
async fn hold_the_helper(desk: &Host) {
    let rule = |from: &str, access: &str| json!({"fromComputer": "laptop", "fromAgent": from, "toAgent": "*", "access": access});
    desk.call("setNetworkRules", json!({"rules": [rule("lead", "allow"), rule("helper", "ask")]})).await;
}

/// A computer from before letters carried a level never takes one that does: an answer that carries none goes there as ever,
/// and one with a third party's words is replaced by why it doesn't come.
#[tokio::test]
async fn a_computer_too_old_for_a_level_hears_why_no_answer_comes() {
    let desk = desk().await;
    let mut laptop = Laptop::start(Reach::App).await;
    laptop.node.go_as_older();
    laptop.join(&desk).await;

    // The desk's rule holds its reviewer to Auto, as by default: the answer carries nothing of that.
    laptop.ask("first").await;
    assert_eq!(laptop.answer().await, ("completed".into(), Access::Allow, "reply: first".into()));

    hold_the_helper(&desk).await;
    let asked = laptop.ask_by_the_helper(&desk).await;
    let why = laptop.hear_why(asked).await;
    assert!(why.contains("Once Codync is updated on laptop, ask again"), "{why}");
}

/// So does an agent its computer can't hold to a level and so refuses the answer for: here a coding agent's session whose
/// request that computer no longer knows.
#[tokio::test]
async fn an_agent_that_cant_be_held_to_a_level_hears_why_no_answer_comes() {
    let desk = desk().await;
    let mut laptop = Laptop::start(Reach::Mailbox { session: "s1".into() }).await;
    laptop.join(&desk).await;
    hold_the_helper(&desk).await;
    let asked = laptop.ask_by_the_helper(&desk).await;

    laptop.restart().await;
    laptop.node.set_rules(vec![Rule::new(Access::Allow, "reviewer@desk", "lead").expect("a rule")]).expect("set it");
    laptop.offer();
    let why = laptop.hear_why(asked).await;
    assert!(why.contains("lead can't be held to asking its user"), "{why}");
}
