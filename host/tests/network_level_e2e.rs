//! What goes along with an answer to another computer, and what its asker there hears when the level it carries can't: a
//! real host, the desk, in one network with the test's own nodes and other hosts.

use codync_network::{Access, Address, Agent, AgentKind, Connector, Letter, Message, Node, Reach, Rule, Sent};
use common::host::Host;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use tokio::sync::mpsc::Receiver;

/// A computer whose agents the test speaks for.
struct Computer {
    node: Node,
    inbox: Receiver<Message>,
    dir: PathBuf,
    /// Its agents, and how each is reached.
    agents: Vec<(&'static str, Reach)>,
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The answer an agent of a [`Computer`] got.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Answer {
    to: String,
    /// How the request ended.
    ended: String,
    /// The level it carries, as a rule names it.
    level: String,
    says: String,
}

/// `says`, answered to `to` at `level`.
fn answered(to: &str, level: &str, says: &str) -> Answer {
    Answer { to: to.into(), ended: "completed".into(), level: level.into(), says: says.into() }
}

impl Computer {
    /// One in the `desk`'s network as `name`, whose `agents` the desk has heard.
    async fn join(desk: &Host, name: &str, agents: impl IntoIterator<Item = (&'static str, Reach)>) -> Self {
        let computer = Self::start(agents).await;
        computer.joins(desk, name).await;
        computer
    }

    async fn start(agents: impl IntoIterator<Item = (&'static str, Reach)>) -> Self {
        let dir = std::env::temp_dir().join(format!("codync-level-e2e-{}", uuid::Uuid::new_v4()));
        let (node, inbox) = Node::start(&dir, &Connector::Private).await.expect("start a node");
        Self { node, inbox, dir, agents: agents.into_iter().collect() }
    }

    fn offer(&self) {
        let agent = |(id, reach): &(&str, Reach)| {
            // A coding agent's session reads its own mail; the rest are bots.
            let kind = if *reach == Reach::App { AgentKind::Codync } else { AgentKind::Codex };
            (Agent { id: (*id).into(), name: (*id).into(), about: String::new(), kind }, reach.clone())
        };
        self.node.set_agents(self.agents.iter().map(agent));
    }

    async fn joins(&self, desk: &Host, name: &str) {
        self.offer();
        self.node.join(&invite(desk).await, name).await.expect("join the desk's network");
        let agents: Vec<&str> = self.agents.iter().map(|(id, _)| *id).collect();
        hears_of(desk, &agents).await;
    }

    /// It is off until [`Self::back`].
    async fn off(&self) {
        self.node.shutdown().await;
    }

    /// It starts again on the same data, and no longer knows what its agents asked. It answers once it offers them
    /// ([`Self::offer`]).
    async fn back(&mut self) {
        let (node, inbox) = Node::start(&self.dir, &Connector::Private).await.expect("start the node again");
        (self.node, self.inbox) = (node, inbox);
    }

    /// The mailbox of its agent `to` takes what the desk's reviewer writes.
    fn open_to_the_reviewer(&self, to: &str) {
        self.node.set_rules(vec![Rule::new(Access::Allow, "reviewer@desk", to).expect("a rule")]).expect("set it");
    }

    async fn send(&self, letter: Letter) {
        assert_eq!(self.node.send(letter).await.expect("the desk takes it"), Sent::Delivered);
    }

    /// Its agent `from` asks the desk's reviewer.
    async fn ask(&self, from: &str, message: &str) {
        self.ask_at("reviewer@desk", from, message).await;
    }

    async fn ask_at(&self, to: &str, from: &str, message: &str) {
        self.send(Letter::new(from, to.parse::<Address>().expect("an address"), message)).await;
    }

    async fn next(&mut self) -> Message {
        let next = tokio::time::timeout(Duration::from_secs(40), self.inbox.recv()).await;
        next.expect("a letter from the desk").expect("the node runs")
    }

    /// What the desk's reviewer asks its agent `to` on the way to an answer.
    async fn asked(&mut self, to: &str) -> Message {
        let asked = self.next().await;
        assert_eq!((asked.to.as_str(), asked.body.split(' ').next(), asked.level), (to, Some("hi"), Access::Allow));
        asked
    }

    /// Its agent answers `asked` with its own words.
    async fn answers(&self, asked: Message) {
        let words = format!("the {}'s words", asked.to);
        self.send(Letter::new(asked.to, asked.from, words).reply_to(asked.id)).await;
    }

    /// The next answer one of its agents gets.
    async fn answer(&mut self) -> Answer {
        let answer = self.next().await;
        assert!(answer.reply_to.is_some(), "{answer:?}");
        let ended = answer.meta.as_ref().and_then(|meta| meta["codync"].as_str()).expect("how it ended").to_owned();
        Answer { to: answer.to, ended, level: answer.level.word().to_owned(), says: answer.body }
    }

    /// Its lead hears that no answer comes, in the desk's own words, and none of the helper's: the reason.
    async fn hear_why(&mut self) -> String {
        let answer = self.answer().await;
        let said = &answer.says;
        assert_eq!((answer.to.as_str(), answer.ended.as_str(), answer.level.as_str()), ("lead", "failed", "allow"));
        assert!(said.starts_with("Couldn't pass the answer on"), "{said}");
        assert!(!said.contains("the helper's words"), "none of what it can't take: {said}");
        answer.says
    }
}

/// An invite to the `desk`'s network, made at the first one.
async fn invite(desk: &Host) -> String {
    if desk.call("networkStatus", json!({})).await["joined"] == false {
        desk.call("networkCreate", json!({"name": "desk", "connector": "private"})).await;
    }
    desk.call("networkInvite", json!({})).await["invite"].as_str().expect("an invite").to_owned()
}

async fn hears_of(host: &Host, agents: &[&str]) {
    common::eventually("it heard what the other computers offer", Duration::from_secs(20), async || {
        let peers = host.call("networkPeers", json!({})).await.to_string();
        agents.iter().all(|id| peers.contains(&format!("\"{id}\"")))
    })
    .await;
}

/// A desk with a bot, Reviewer.
async fn desk() -> Host {
    let desk = Host::start().await;
    desk.able_bot("Reviewer").await;
    desk
}

/// The desk holds the agent called `who` of any computer to Ask and lets everyone else there work freely.
async fn hold(desk: &Host, who: &str) {
    let rule =
        |from: &str, access: &str| json!({"fromComputer": "*", "fromAgent": from, "toAgent": "*", "access": access});
    desk.call("setNetworkRules", json!({"rules": [rule(who, "ask"), rule("*", "allow")]})).await;
}

/// Every turn on `host` is over.
async fn at_rest(host: &Host) {
    common::eventually("the turns ended", Duration::from_secs(20), async || {
        host.snapshot().await["bots"].as_array().expect("bots").iter().all(|b| b["status"] == "idle")
    })
    .await;
}

/// What each conversation on `host` whose row passes `of` says, oldest first.
async fn said_in(host: &Host, of: impl Fn(&Value) -> bool) -> Vec<Vec<Value>> {
    let bots = host.snapshot().await["bots"].as_array().expect("bots").clone();
    let mut pages = vec![];
    for talk in bots.iter().filter(|b| b["conversation"].is_object() && of(b)) {
        let page = host.call("history", json!({"botId": talk["id"]})).await;
        pages.push(page["entries"].as_array().expect("entries").clone());
    }
    pages
}

/// The desk's conversation with `peer` says `text`, for the `n`th time.
async fn says(desk: &Host, peer: &str, text: &str, n: usize) {
    common::eventually(text, Duration::from_secs(40), async || {
        let pages = said_in(desk, |b| b["conversation"]["peer"]["id"] == peer).await;
        pages.iter().flatten().filter(|e| e["data"]["text"] == text).count() == n
    })
    .await;
}

/// A computer from before letters carried a level never takes one that does: an answer that carries none goes there as ever,
/// and one with a third party's words is replaced by why it doesn't come.
#[tokio::test]
async fn a_computer_too_old_for_a_level_hears_why_no_answer_comes() {
    let desk = desk().await;
    let mut laptop = Computer::start([("lead", Reach::App), ("helper", Reach::App)]).await;
    laptop.node.go_as_older();
    laptop.joins(&desk, "laptop").await;

    // The desk's rule holds its reviewer to Auto, as by default: the answer carries nothing of that.
    laptop.ask("lead", "first").await;
    assert_eq!(laptop.answer().await, answered("lead", "allow", "reply: first"));

    hold(&desk, "helper").await;
    laptop.ask("lead", "DELEGATE helper@laptop hi").await;
    let asked = laptop.asked("helper").await;
    at_rest(&desk).await;
    laptop.answers(asked).await;
    let why = laptop.hear_why().await;
    assert!(why.contains("Once Codync is updated on laptop, ask again"), "{why}");
}

/// Why the reviewer didn't finish goes back as it is, unless it may repeat what a third party said on the way: then the
/// asker hears where the user finds it. Neither carries a level, so it comes whatever the asker's computer can read.
#[tokio::test]
async fn why_no_answer_came_is_told_elsewhere_only_where_it_repeats_no_third_partys_words() {
    for older in [false, true] {
        let desk = desk().await;
        let mut laptop = Computer::start([("lead", Reach::App), ("helper", Reach::App)]).await;
        if older {
            laptop.node.go_as_older();
        }
        laptop.joins(&desk, "laptop").await;
        let failed = |says: &str| Answer { ended: "failed".into(), ..answered("lead", "allow", says) };

        // The desk's rule holds its reviewer to Auto, as by default.
        laptop.ask("lead", "FAIL").await;
        let why = laptop.answer().await;
        assert!(why.says.starts_with("Couldn't finish: ") && why.says.contains("turn did not complete"), "{why:?}");
        assert_eq!(why, failed(&why.says));

        hold(&desk, "helper").await;
        laptop.ask("lead", "DELEGATE helper@laptop hi").await;
        let asked = laptop.asked("helper").await;
        at_rest(&desk).await;
        laptop.send(Letter::new(asked.to, asked.from, "FAIL_REPLY the helper's words").reply_to(asked.id)).await;
        let sees_why = "It did not finish; partial work may have happened. The user sees why in the conversation on \
            that computer.";
        assert_eq!(laptop.answer().await, failed(sees_why), "older: {older}");
    }
}

/// So does an agent its computer can't hold to a level and so refuses the answer for: here a coding agent's session whose
/// request that computer no longer knows.
#[tokio::test]
async fn an_agent_that_cant_be_held_to_a_level_hears_why_no_answer_comes() {
    let desk = desk().await;
    let agents = [("lead", Reach::Mailbox { session: "s1".into() }), ("helper", Reach::App)];
    let mut laptop = Computer::join(&desk, "laptop", agents).await;
    hold(&desk, "helper").await;
    laptop.ask("lead", "DELEGATE helper@laptop hi").await;
    let asked = laptop.asked("helper").await;
    at_rest(&desk).await;

    laptop.off().await;
    laptop.back().await;
    laptop.open_to_the_reviewer("lead");
    laptop.offer();
    laptop.answers(asked).await;
    let why = laptop.hear_why().await;
    assert!(why.contains("lead can't be held to asking its user"), "{why}");
}

/// The answer had to wait for the asker's computer, which can't take it once it is back: its lead hears why all the same.
#[tokio::test]
async fn an_answer_that_waited_for_a_computer_that_cant_take_it_says_why() {
    let desk = desk().await;
    let mut server = Computer::join(&desk, "server", [("helper", Reach::App)]).await;
    let mut laptop = Computer::join(&desk, "laptop", [("lead", Reach::Mailbox { session: "s1".into() })]).await;
    hold(&desk, "helper").await;
    let (refuses, too_old) = ("lead can't be held to asking its user", "Once Codync is updated on laptop");
    for (round, says_why) in [refuses, too_old].into_iter().enumerate() {
        laptop.ask("lead", &format!("DELEGATE helper@server hi until {says_why}")).await;
        let asked = server.asked("helper").await;
        at_rest(&desk).await;
        laptop.off().await;
        server.answers(asked).await;
        says(&desk, "lead@laptop", "Relayed: the helper's words", round + 1).await;
        at_rest(&desk).await;

        laptop.back().await;
        if says_why == too_old {
            laptop.node.go_as_older();
        }
        laptop.open_to_the_reviewer("lead");
        laptop.offer();
        let why = laptop.hear_why().await;
        assert!(why.contains(says_why), "{why}");
    }
}

/// What others say holds the rest of the round, whichever of the reviewer's turns reads it: every answer from there on
/// carries it. The next round begins with none of it.
#[tokio::test]
async fn an_answer_carries_what_others_said_before_in_its_round() {
    let desk = desk().await;
    let agents = ["lead", "helper", "scout"].map(|id| (id, Reach::App));
    let mut laptop = Computer::join(&desk, "laptop", agents).await;
    hold(&desk, "helper").await;
    laptop.ask("lead", "DELEGATE_EACH helper@laptop,scout@laptop hi").await;
    let (helper, scout) = (laptop.asked("helper").await, laptop.asked("scout").await);
    at_rest(&desk).await;
    laptop.answers(helper).await;
    says(&desk, "helper@laptop", "the helper's words", 1).await;
    // Its turn on both answers comes with the scout's.
    laptop.ask("lead", "meanwhile").await;
    assert_eq!(laptop.answer().await, answered("lead", "ask", "reply: meanwhile"));
    at_rest(&desk).await;
    laptop.answers(scout).await;
    let both = "Relayed: the helper's words | the scout's words";
    assert_eq!(laptop.answer().await, answered("lead", "ask", both));

    at_rest(&desk).await;
    laptop.ask("lead", "later").await;
    assert_eq!(laptop.answer().await, answered("lead", "allow", "reply: later"));
}

/// A bot the desk's reviewer asks on the way to an answer: one of the desk's own, or of another computer's.
struct Helper<'a> {
    on: &'a Host,
    bot: String,
    /// What the reviewer calls it.
    id: String,
}

impl<'a> Helper<'a> {
    /// The desk's own Writer.
    async fn on_the_desk(desk: &'a Host) -> Self {
        let bot = desk.able_bot("Writer").await;
        Self { on: desk, id: bot.clone(), bot }
    }

    /// The Helper of `laptop`, whose words the desk takes freely.
    async fn on_the_laptop(laptop: &'a Host, desk: &Host) -> Self {
        let bot = laptop.able_bot("Helper").await;
        let join = json!({"invite": invite(desk).await, "name": "laptop", "connector": "private"});
        laptop.call("networkJoin", join).await;
        hears_of(desk, &["helper"]).await;
        hears_of(laptop, &["reviewer"]).await;
        let free = json!({"fromComputer": "laptop", "fromAgent": "*", "toAgent": "*", "access": "allow"});
        desk.call("setNetworkRules", json!({"rules": [free]})).await;
        Self { on: laptop, bot, id: "helper@laptop".into() }
    }

    /// Asks the reviewer to ask it `message`.
    fn told(&self, message: &str) -> String {
        format!("DELEGATE {} {message}", self.id)
    }

    /// It was asked `n` things in one conversation that it hasn't answered yet.
    async fn has_open(&self, n: usize) {
        common::eventually("it has the requests", Duration::from_secs(20), async || {
            let open = |e: &&Value| ["queued", "sent"].iter().any(|s| e["data"]["request"]["status"] == *s);
            let its = |talk: &Value| talk["members"].as_array().expect("members").contains(&json!(self.bot));
            said_in(self.on, its).await.iter().any(|page| page.iter().filter(open).count() == n)
        })
        .await;
    }

    /// It may answer what it was told to `BLOCK` on.
    fn may_answer(&self) {
        std::fs::write(self.on.workspace(&self.bot).join("release"), "").expect("let the helper answer");
    }
}

/// A phone whose agents ask the desk, which holds each at Auto, as by default.
async fn phone(desk: &Host) -> Computer {
    Computer::join(desk, "phone", ["lead", "scout", "guest", "critic"].map(|id| (id, Reach::App))).await
}

/// Two agents of the phone have the reviewer ask one `helper`, the second while the first still waits: the helper reads
/// both in one conversation, so either answer may repeat what the other asked and carries the level the desk holds that
/// one at. An agent that asks alone gets an answer that carries none, before and after.
async fn asked_for_two_at_once(phone: &mut Computer, helper: &Helper<'_>) {
    phone.ask("lead", &helper.told("alone")).await;
    assert_eq!(phone.answer().await, answered("lead", "allow", "Relayed: reply: alone"));

    at_rest(helper.on).await;
    phone.ask("scout", &helper.told("BLOCK")).await;
    helper.has_open(1).await;
    phone.ask("lead", &helper.told("meanwhile")).await;
    helper.has_open(2).await;
    if helper.id == "helper@laptop" {
        // The reviewer has its say in that conversation too, before either is answered: what a third has the helper ask.
        phone.ask_at("helper@laptop", "guest", "DELEGATE reviewer@desk hi").await;
        assert_eq!(phone.answer().await, answered("guest", "auto", "Relayed: reply: hi"));
    }
    helper.may_answer();
    let mut answers = [phone.answer().await, phone.answer().await];
    answers.sort();
    let to_lead = answered("lead", "auto", "Relayed: reply: meanwhile");
    assert_eq!(answers, [to_lead, answered("scout", "auto", "Relayed: reply: BLOCK")]);

    at_rest(helper.on).await;
    phone.ask("lead", &helper.told("later")).await;
    assert_eq!(phone.answer().await, answered("lead", "allow", "Relayed: reply: later"));
}

#[tokio::test]
async fn an_answer_carries_what_another_asked_a_bot_of_the_same_computer_meanwhile() {
    let desk = desk().await;
    let mut phone = phone(&desk).await;
    asked_for_two_at_once(&mut phone, &Helper::on_the_desk(&desk).await).await;
}

#[tokio::test]
async fn an_answer_carries_what_another_asked_a_bot_of_another_computer_meanwhile() {
    let desk = desk().await;
    let mut phone = phone(&desk).await;
    let laptop = Host::start().await;
    asked_for_two_at_once(&mut phone, &Helper::on_the_laptop(&laptop, &desk).await).await;
}

/// A guest held to asking the user tells the reviewer something in the scout's round, which goes on.
async fn a_guest_speaks(desk: &Host, phone: &mut Computer) {
    hold(desk, "guest").await;
    // The critic's answer never comes, so the scout's round goes on.
    phone.ask("scout", "DELEGATE_EACH guest@phone,critic@phone hi").await;
    let (guest, _critic) = (phone.asked("guest").await, phone.asked("critic").await);
    at_rest(desk).await;
    phone.answers(guest).await;
    says(desk, "guest@phone", "the guest's words", 1).await;
    at_rest(desk).await;
}

/// After a guest spoke the scout has the reviewer ask the `helper`: the answer the lead gets of that same helper meanwhile
/// may repeat the guest's words too.
async fn asked_after_a_guest_spoke(desk: &Host, phone: &mut Computer, helper: &Helper<'_>) {
    a_guest_speaks(desk, phone).await;
    phone.ask("scout", &helper.told("BLOCK")).await;
    helper.has_open(1).await;
    phone.ask("lead", &helper.told("meanwhile")).await;
    helper.has_open(2).await;
    helper.may_answer();
    let mut answers = [phone.answer().await, phone.answer().await];
    answers.sort();
    let to_lead = answered("lead", "ask", "Relayed: reply: meanwhile");
    assert_eq!(answers, [to_lead, answered("scout", "ask", "Relayed: reply: BLOCK")]);
}

#[tokio::test]
async fn an_answer_carries_what_others_had_said_to_who_else_asked_a_bot_of_the_same_computer() {
    let desk = desk().await;
    let mut phone = phone(&desk).await;
    asked_after_a_guest_spoke(&desk, &mut phone, &Helper::on_the_desk(&desk).await).await;
}

#[tokio::test]
async fn an_answer_carries_what_others_had_said_to_who_else_asked_a_bot_of_another_computer() {
    let desk = desk().await;
    let mut phone = phone(&desk).await;
    let laptop = Host::start().await;
    asked_after_a_guest_spoke(&desk, &mut phone, &Helper::on_the_laptop(&laptop, &desk).await).await;
}

/// A helper that can't be held to a level is told none of the guest's words, so its answer to the lead carries nothing of
/// them. What it asks itself after that round is answered as ever.
#[tokio::test]
async fn an_answer_carries_nothing_of_what_its_helper_couldnt_be_told() {
    let desk = desk().await;
    let mut phone = phone(&desk).await;
    let mut server = Computer::start([("helper", Reach::App)]).await;
    server.node.go_as_older();
    server.joins(&desk, "server").await;
    a_guest_speaks(&desk, &mut phone).await;
    phone.ask("scout", "DELEGATE helper@server the guest's news").await;
    says(&desk, "helper@server", "the guest's news", 1).await;
    phone.ask("lead", "DELEGATE helper@server hi").await;
    let asked = server.asked("helper").await;
    at_rest(&desk).await;
    server.answers(asked).await;
    assert_eq!(phone.answer().await, answered("lead", "allow", "Relayed: the helper's words"));
    at_rest(&desk).await;
    server.ask("helper", "how is it going").await;
    assert_eq!(server.answer().await, answered("helper", "allow", "reply: how is it going"));
}

/// The same for a coding agent's session, whatever Codync its computer has: nothing can hold it. Its own words may go
/// back to it from a turn they hold.
#[tokio::test]
async fn a_session_elsewhere_hears_its_own_held_words_again_and_nobody_elses() {
    let desk = Host::start().await;
    let reviewer = desk.able_bot("Reviewer").await;
    let mut phone = phone(&desk).await;
    let mut server = Computer::start([("helper", Reach::Mailbox { session: "s1".into() })]).await;
    server.open_to_the_reviewer("helper");
    server.joins(&desk, "server").await;
    a_guest_speaks(&desk, &mut phone).await;
    phone.ask("scout", "TRY helper@server the guest's news").await;
    let refused = phone.answer().await;
    assert_eq!((refused.to.as_str(), refused.level.as_str()), ("scout", "ask"), "{refused:?}");
    assert!(refused.says.contains("helper can't be held to asking its user"), "{refused:?}");

    hold(&desk, "helper").await;
    let asks_on = json!(["chat", "send_message", {"to": "bot:helper@server", "text": "hi again"}]);
    let rule = json!([{"when": "the helper's words", "calls": [asks_on], "say": "I asked on."}]);
    std::fs::write(desk.workspace(&reviewer).join("script.json"), rule.to_string()).expect("write the script");
    phone.ask("lead", "DELEGATE helper@server hi").await;
    // Its answer holds the reviewer's turn to Ask, and what that turn asks it carries no level.
    for _ in ["hi", "hi again"] {
        let asked = server.asked("helper").await;
        at_rest(&desk).await;
        server.answers(asked).await;
    }
    assert_eq!(phone.answer().await, answered("lead", "ask", "Relayed: the helper's words"));
}

/// What another agent asked before, and was answered, is over for a helper on another computer too: later answers carry
/// nothing of it.
#[tokio::test]
async fn an_answer_carries_nothing_of_what_another_asked_before() {
    let desk = desk().await;
    let mut phone = phone(&desk).await;
    let laptop = Host::start().await;
    let helper = Helper::on_the_laptop(&laptop, &desk).await;
    for (from, word) in [("scout", "first"), ("lead", "second"), ("lead", "third")] {
        phone.ask(from, &helper.told(word)).await;
        assert_eq!(phone.answer().await, answered(from, "allow", &format!("Relayed: reply: {word}")));
        at_rest(&laptop).await;
    }
}
