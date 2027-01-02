//! What this computer answers: joins, hellos and letters for its agents.

use super::{Inner, Joiner, check_name, locked, remember};
use crate::guard::digest;
use crate::reach::Reach;
use crate::roster::Change;
use crate::rules::{self, Access};
use crate::types::Message;
use crate::wire::{self, CloudMember, Envelope, Request, Response};
use anyhow::{Context, Result, anyhow, bail};
use iroh::EndpointId;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use std::fmt;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// How long a computer that isn't a member may take to say what it wants.
const JOIN_WITHIN: Duration = Duration::from_secs(10);
/// Letters remembered as taken, for spotting a sender's retry.
const TAKEN_MAX: usize = 1000;

#[derive(Debug)]
pub(super) struct Handler(pub(super) Arc<Inner>);

impl fmt::Debug for Inner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inner").field("me", &self.me().fmt_short().to_string()).finish_non_exhaustive()
    }
}

impl ProtocolHandler for Handler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        self.0.accepted(&conn);
        take_requests(Arc::downgrade(&self.0), conn).await;
        Ok(())
    }
}

/// Answers every request that comes on `conn`, whichever side opened it, until it closes.
pub(super) async fn take_requests(inner: Weak<Inner>, conn: Connection) {
    let peer = conn.remote_id();
    let id = conn.stable_id();
    while let Ok((send, recv)) = conn.accept_bi().await {
        // A node dropped without a shutdown answers nothing more.
        let Some(inner) = inner.upgrade() else { return };
        inner.adopt(&conn);
        tokio::spawn(async move {
            if let Err(e) = serve(&inner, peer, id, send, recv).await {
                tracing::debug!(peer = %peer.fmt_short(), error = format!("{e:#}"), "request failed");
            }
        });
    }
}

async fn serve(
    inner: &Arc<Inner>,
    peer: EndpointId,
    conn: usize,
    mut send: SendStream,
    mut recv: RecvStream,
) -> Result<()> {
    let request = if inner.knows(&peer) {
        wire::read(&mut recv).await?
    } else {
        let asked =
            tokio::time::timeout(JOIN_WITHIN, wire::read_join(&mut recv)).await.context("it took too long")??;
        let Some(request) = asked else { return wire::answer(&mut send, &inner.refuse_stranger(&peer)).await };
        request
    };
    #[cfg(any(test, feature = "test-support"))]
    if matches!(request, Request::DeliverHeld { .. }) && inner.older.load(Ordering::Relaxed) {
        bail!("an older version knows no such request");
    }
    if matches!(request, Request::Call { .. }) {
        return inner.take_call(peer, conn, request, send).await;
    }
    let response = inner.answer(peer, request).await;
    wire::answer(&mut send, &response).await
}

fn refuse(reason: impl Into<String>) -> Response {
    Response::Refused { reason: reason.into() }
}

impl Inner {
    /// Whether `peer` is a member now, so it may say more than that it wants to join.
    fn knows(&self, peer: &EndpointId) -> bool {
        locked(&self.roster).as_ref().is_some_and(|r| r.is_member(peer))
    }

    /// What a computer that isn't a member hears, whatever it asks but to join.
    fn refuse_stranger(&self, peer: &EndpointId) -> Response {
        refuse(match locked(&self.roster).as_ref() {
            None => "this computer isn't in a network",
            Some(r) if r.is_removed(peer) => "this computer was removed from the network",
            Some(_) => "not a member of this network",
        })
    }

    async fn answer(self: &Arc<Self>, peer: EndpointId, request: Request) -> Response {
        if let Request::Join { network, secret, name } = request {
            return self.admit(peer, &network, &secret, &name).unwrap_or_else(|e| refuse(format!("{e:#}")));
        }
        let Some(roster) = self.roster().ok().filter(|r| r.is_member(&peer)) else {
            return self.refuse_stranger(&peer);
        };
        // It answers, so letters that waited for it can go.
        self.clone().flush(peer);
        match request {
            Request::Hello { roster: theirs, offer } => {
                if let Err(e) = self.merge(&theirs) {
                    tracing::warn!(error = format!("{e:#}"), "couldn't save the roster");
                }
                self.saw(peer, Some(offer));
                Response::Hello { roster: self.roster().unwrap_or(roster), offer: self.offer() }
            }
            Request::Deliver { envelope } | Request::DeliverHeld { envelope } => self.take(peer, envelope).await,
            Request::Cancel { id } => {
                self.cancel_call(peer, &id);
                Response::Stored
            }
            Request::Join { .. } | Request::Call { .. } => unreachable!("handled above"),
        }
    }

    /// A letter for one of this computer's agents: checked, then handed to the app or knocked
    /// into the agent's harness.
    pub(super) async fn take(self: &Arc<Self>, peer: EndpointId, envelope: Envelope) -> Response {
        if let Err(e) = wire::check(&envelope) {
            return refuse(e.to_string());
        }
        if !self.ready.load(Ordering::Acquire) {
            return Response::Later { reason: "this computer is still starting".into() };
        }
        let key = format!("{peer}:{}", envelope.id);
        if locked(&self.taken).contains(&key) {
            // The sender didn't hear back the first time; it was already delivered.
            return Response::Stored;
        }
        // Without a network, only this computer's own agents write here.
        let roster = locked(&self.roster).clone();
        let name = |id: &EndpointId| roster.as_ref().map_or_else(|| "local".into(), |r| r.name(id));
        // This computer's rules, for letters from the others that don't answer one of its own.
        let answers = self.answers(peer, &envelope);
        let known = locked(&self.agents).iter().find(|(a, _)| a.id == envelope.to).map(|(_, r)| r.clone());
        let access = if peer == self.me() {
            Access::Allow
        } else if matches!(known, Some(Reach::Mailbox { .. })) && !answers {
            // A session's mailbox is open only to the senders a rule names it for.
            rules::mailbox_access(&locked(&self.rules), &name(&peer), &envelope.from, &envelope.to)
        } else {
            let default = *locked(&self.default_access);
            rules::access(&locked(&self.rules), default, &name(&peer), &envelope.from, &envelope.to)
        };
        let access = match access {
            Access::Deny if !answers => {
                return refuse(format!("{} doesn't take messages from {}@{}", envelope.to, envelope.from, name(&peer)));
            }
            // An answer this computer asked for comes in whatever the rules say now, never freer than `ask`.
            Access::Deny => Access::Ask,
            access => access,
        };
        let reach = match known {
            Some(reach) => reach,
            // An answer to an agent that has since been renamed, gone or kept off the network: the
            // app knows its request by id and still takes it. Only a real answer: one this
            // computer asked for.
            None if envelope.reply_to.is_some() && answers => Reach::App,
            None => return refuse(format!("{} has no agent called {}", name(&self.me()), envelope.to)),
        };
        // Only the app can hold an agent to a ceiling: a session the network knocks on acts as it likes.
        // An answer too: it is text from that computer like a request. An answer the app keeps for a
        // session that asked (its mailbox) is only read, like an answer to the app's own agents.
        let held_by_app = reach == Reach::App || (answers && reach.by_app());
        // The level the sender's turn was held to travels with the letter: it can only make the work stricter.
        if access.max(envelope.carried()).is_ceiling() && !held_by_app {
            return refuse(format!(
                "{} can't be held to asking its user, so it doesn't take messages from {}@{}",
                envelope.to,
                envelope.from,
                name(&peer)
            ));
        }
        let pair = format!("{peer}/{}>{}", envelope.from, envelope.to);
        let meta = envelope.meta.as_ref().map(ToString::to_string).unwrap_or_default();
        // Two answers to two different letters may well say the same thing ("Done.").
        let said = digest(&[&envelope.body, &meta, envelope.reply_to.as_deref().unwrap_or_default()]);
        // An answer that says how the request ended (`meta`) is the last one past the rules.
        let ended = envelope.reply_to.clone().filter(|_| answers && envelope.ends_request());
        // One such answer comes for each request sent, so it isn't held to its computer's budget: the first, not those
        // that come while it is handed over.
        let ending = |now: bool| ended.as_deref().is_some_and(|request| locked(&self.asked).ending(request, peer, now));
        let free = ending(true);
        let counted = (peer != self.me() && !free).then_some(peer);
        {
            let (mut guard, now) = (locked(&self.guard), Instant::now());
            if let Some(Err(reason)) = counted.map(|computer| guard.room(computer, now)) {
                return Response::Later { reason };
            }
            if let Err(reason) = guard.admit(pair.clone(), said, now) {
                if free {
                    ending(false);
                    // A final reply cannot be recreated by the sender once refused. Keep it in
                    // the remote outbox until the pair refills, without relaxing duplicate checks.
                    if peer != self.me() && matches!(reason, crate::guard::PairLimit::Busy(_)) {
                        self.deferred_answer.store(true, Ordering::Relaxed);
                        return Response::Later { reason: super::PAIR_BUSY.into() };
                    }
                }
                return refuse(reason.to_string());
            }
            if let Some(computer) = counted {
                guard.took(computer);
            }
        }
        // A recipient can reply as soon as delivery wakes it, before the handoff returns.
        // Keep this bounded metadata even on failure: a harness may already have seen the letter.
        self.heard(&envelope.id, envelope.hops);
        let handed_over = self.hand_over(&reach, envelope.open(name(&peer), access)).await;
        match handed_over {
            Ok(()) => {
                remember(&mut locked(&self.taken), key, TAKEN_MAX);
                if let Some(request) = ended {
                    locked(&self.asked).ended(&request, peer);
                }
                Response::Stored
            }
            Err(e) => {
                // Not delivered, so the same words may come again.
                locked(&self.guard).forget(&pair);
                if free {
                    ending(false);
                }
                refuse(format!("{e:#}"))
            }
        }
    }

    async fn hand_over(&self, reach: &Reach, message: Message) -> Result<()> {
        if reach.by_app() {
            return self.inbox.try_send(message).map_err(|_| anyhow!("too many unread messages; try again later"));
        }
        if !message.wake {
            locked(&self.held).keep(message);
            return Ok(());
        }
        let batch = locked(&self.held).with(message);
        let reply_command = locked(&self.reply_command).clone();
        let knocked = reach.knock(&batch, &reply_command).await;
        if knocked.is_err() {
            locked(&self.held).put_back(batch);
        }
        knocked
    }

    fn admit(self: &Arc<Self>, peer: EndpointId, network: &EndpointId, secret: &str, name: &str) -> Result<Response> {
        let mut guard = locked(&self.roster);
        let roster = guard.as_mut().ok_or_else(|| anyhow!("this computer isn't in a network"))?;
        if roster.network != *network {
            bail!("this invite is for another network");
        }
        if roster.is_removed(&peer) {
            bail!("this computer was removed from the network; reset its key to join again");
        }
        let name = roster.free_name(&check_name(name)?, &peer);
        // Single use: taken only once everything else checks out.
        let invited = locked(&self.invites).remove(secret).filter(|invited| invited.until > Instant::now());
        let Some(invited) = invited else { bail!("this invite expired or was already used") };
        let key = self.endpoint.secret_key();
        roster
            .sign(key, wire::now_ms(), Change::Admit { id: peer, name })
            .map_err(|_| anyhow!("this computer can no longer invite: only the owner and admins can"))?;
        let welcome = Response::Welcome { roster: roster.clone() };
        self.save(roster)?;
        drop(guard);
        if let Joiner::Cloud { provider } = invited.joiner {
            locked(&self.clouds).insert(peer, CloudMember { id: peer, provider });
        }
        self.joined(peer);
        tracing::info!(peer = %peer.fmt_short(), "a computer joined the network");
        self.clone().hello_all();
        Ok(welcome)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::agent;
    use super::*;
    use crate::node::Node;
    use crate::types::{Connector, Letter, Sent};
    use serde_json::json;
    use std::sync::Mutex;
    use std::task::{Wake, Waker};
    use tokio::sync::mpsc::Receiver;

    struct ObserveHops {
        inner: Arc<Inner>,
        letter: String,
        observed: Mutex<Option<u8>>,
    }

    impl Wake for ObserveHops {
        fn wake(self: Arc<Self>) {
            *locked(&self.observed) = self.inner.hops_of(&self.letter);
        }
    }

    #[tokio::test]
    async fn reply_hops_are_available_when_delivery_wakes_the_recipient() {
        let dir = std::env::temp_dir().join(format!("codync-network-hops-{}", wire::random_hex(8)));
        let started = Node::start(&dir, &Connector::Private).await;
        let (node, mut inbox) = started.expect("start an isolated node");
        node.set_agents(["sender", "recipient"].map(agent));
        let recipient = node.resolve("recipient").expect("local recipient");
        let letter = Letter::new("sender", recipient, "reply immediately").hops(3);
        let observer =
            Arc::new(ObserveHops { inner: node.inner.clone(), letter: letter.id.clone(), observed: Mutex::new(None) });
        let waker = Waker::from(observer.clone());
        let mut context = std::task::Context::from_waker(&waker);
        assert!(inbox.poll_recv(&mut context).is_pending());

        let sent = node.send(letter).await;
        assert_eq!(sent.expect("deliver locally"), Sent::Delivered);
        let delivered_hops = *locked(&observer.observed);
        node.shutdown().await;
        std::fs::remove_dir_all(dir).expect("remove isolated state");
        assert_eq!(delivered_hops, Some(3), "an immediately woken reader must retain the reply chain");
    }

    /// The app was started again while its question waited, its agent goes by another name by now and the user closed the
    /// way in: the answer comes all the same, at `ask`. Nothing else from there does.
    #[tokio::test]
    async fn an_answer_to_a_letter_sent_before_a_restart_still_comes_in() {
        use crate::rules::Rule;
        let root = std::env::temp_dir().join(format!("codync-network-restart-{}", wire::random_hex(8)));
        let desk = async || Node::start(&root.join("desk"), &Connector::Private).await;
        let (before, _) = desk().await.expect("start desk");
        before.create("desk").expect("create");
        before.set_agents([agent("lead")]);
        let (laptop, mut asked) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("start laptop");
        laptop.set_agents([agent("reviewer")]);
        laptop.join(&before.invite().expect("invite"), "laptop").await.expect("join");
        before.peers().await.expect("hear laptop");
        let to = before.resolve("reviewer@laptop").expect("offered");
        let question = Letter::new("lead", to, "ready?");
        let id = question.id.clone();
        assert_eq!(before.send(question).await.expect("asked"), Sent::Delivered);
        asked.recv().await.expect("the laptop's app takes it");
        before.shutdown().await;

        let (after, mut inbox) = desk().await.expect("start desk again");
        after.set_rules(vec![Rule::new(Access::Deny, "*@laptop", "*").expect("a rule")]).expect("rules");
        after.still_asks(&id, "lead", "laptop");
        after.set_agents([agent("boss")]);
        after.peers().await.expect("hear laptop");
        let lead = || "lead@desk".parse().expect("an address");
        laptop.send(Letter::new("reviewer", lead(), "hi")).await.expect_err("a letter of its own");
        let other = Letter::new("reviewer", lead(), "Yes.").reply_to("another question");
        laptop.send(other).await.expect_err("nobody here asked that");
        let answer = Letter::new("reviewer", lead(), "Yes.").reply_to(id);
        assert_eq!(laptop.send(answer).await.expect("an answer"), Sent::Delivered);
        let taken = inbox.recv().await.expect("the app takes it");
        assert_eq!((taken.body.as_str(), taken.access), ("Yes.", Access::Ask));
        for node in [&after, &laptop] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_mailbox_takes_letters_only_where_a_rule_allows_them() {
        use crate::rules::Rule;
        use crate::wire::{Agent, AgentKind};
        let root = std::env::temp_dir().join(format!("codync-network-mailbox-{}", wire::random_hex(8)));
        let (desk, mut inbox) = Node::start(&root.join("desk"), &Connector::Private).await.expect("start desk");
        desk.create("desk").expect("create");
        // A host's default: letters come in under a ceiling, which a session can't be held to.
        desk.set_default_access(Access::Auto);
        let session = Agent {
            id: "api-claude".into(),
            name: "Fix login".into(),
            about: String::new(),
            kind: AgentKind::ClaudeCode,
        };
        desk.set_agents([(session, Reach::Mailbox { session: "claude-code:s1".into() })]);
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("start laptop");
        laptop.set_agents([agent("lead")]);
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("join");
        laptop.peers().await.expect("hear desk");
        let to = laptop.resolve("api-claude@desk").expect("offered");
        let refused = laptop.send(Letter::new("lead", to.clone(), "hi")).await.expect_err("under a ceiling");
        // No rule names it: the default (a ceiling, or anything else) never opens a mailbox.
        assert!(format!("{refused:#}").contains("doesn't take messages"), "{refused:#}");
        desk.set_rules(vec![Rule::new(Access::Allow, "lead@laptop", "api-claude").expect("a rule")]).expect("rules");
        assert_eq!(laptop.send(Letter::new("lead", to, "hi again")).await.expect("allowed"), Sent::Delivered);
        let taken = inbox.recv().await.expect("the app takes it");
        assert_eq!((taken.to.as_str(), taken.body.as_str()), ("api-claude", "hi again"));
        for node in [&desk, &laptop] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_mailbox_takes_the_answer_to_its_own_request_under_a_ceiling() {
        use crate::wire::{Agent, AgentKind};
        let root = std::env::temp_dir().join(format!("codync-network-answer-{}", wire::random_hex(8)));
        let (desk, mut inbox) = Node::start(&root.join("desk"), &Connector::Private).await.expect("start desk");
        desk.create("desk").expect("create");
        desk.set_default_access(Access::Auto);
        let session = Agent {
            id: "api-claude".into(),
            name: "api-claude".into(),
            about: String::new(),
            kind: AgentKind::ClaudeCode,
        };
        desk.set_agents([(session, Reach::Mailbox { session: "claude-code:s1".into() })]);
        let (laptop, mut laptop_inbox) =
            Node::start(&root.join("laptop"), &Connector::Private).await.expect("start laptop");
        laptop.set_agents([agent("lead")]);
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("join");
        laptop.peers().await.expect("hear desk");
        desk.peers().await.expect("hear laptop");
        let lead = desk.resolve("lead@laptop").expect("offered");
        let question = Letter::new("api-claude", lead, "status?");
        let id = question.id.clone();
        assert_eq!(desk.send(question).await.expect("asked"), Sent::Delivered);
        laptop_inbox.recv().await.expect("the lead's app takes it");
        let to = laptop.resolve("api-claude@desk").expect("offered");
        let answer = Letter::new("lead", to, "all green").reply_to(id);
        assert_eq!(laptop.send(answer).await.expect("an answer it asked for"), Sent::Delivered);
        assert_eq!(inbox.recv().await.expect("kept for the session").body, "all green");
        for node in [&desk, &laptop] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Two computers in one network: `desk`, its owner, offers `lead`, and `laptop` the agents given.
    async fn desk_and_laptop(root: &std::path::Path, agents: &[String]) -> (Node, Receiver<Message>, Node) {
        let (desk, inbox) = Node::start(&root.join("desk"), &Connector::Private).await.expect("start desk");
        desk.create("desk").expect("create");
        desk.set_agents([agent("lead")]);
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("start laptop");
        laptop.set_agents(agents.iter().map(|a| agent(a)));
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("join");
        desk.peers().await.expect("hear laptop");
        (desk, inbox, laptop)
    }

    #[tokio::test]
    async fn a_final_answer_waits_for_pair_capacity_then_arrives_once() {
        let root = std::env::temp_dir().join(format!("codync-network-answer-{}", wire::random_hex(8)));
        let (desk, mut inbox, laptop) = desk_and_laptop(&root, &["reviewer".into(), "writer".into()]).await;
        let lead = || "lead@desk".parse().expect("address");
        let send = |text: &str| Letter::new("reviewer", lead(), text.to_owned());
        let request = wire::random_hex(12);
        desk.still_asks(&request, "lead", "laptop");
        for n in 0..5 {
            assert_eq!(laptop.send(send(&format!("progress {n}"))).await.unwrap(), Sent::Delivered);
            inbox.try_recv().unwrap();
        }
        assert!(laptop.send(send("ordinary")).await.is_err());
        let answer = || send("done").reply_to(request.clone()).meta(json!({"codync":"answered"}));
        let letter = answer();
        let id = letter.id.clone();
        assert_eq!(laptop.send(letter).await.unwrap(), Sent::Queued);
        laptop.inner.drain(desk.id()).await;
        assert!(inbox.try_recv().is_err());
        assert!(laptop.inner.waits_for(desk.id()));
        let other = Letter::new("writer", lead(), "independent");
        assert_eq!(laptop.send(other).await.unwrap(), Sent::Delivered);
        assert_eq!(inbox.try_recv().unwrap().body, "independent");
        // Restore capacity without waiting for the two-minute refill.
        *locked(&desk.inner.guard) = crate::guard::Guard::default();
        laptop.inner.drain(desk.id()).await;
        let got = inbox.try_recv().unwrap();
        assert_eq!(got.id, id);
        assert_eq!(got.reply_to.as_deref(), Some(request.as_str()));
        assert!(!laptop.inner.waits_for(desk.id()));
        assert!(laptop.send(answer()).await.is_err());
        assert!(inbox.try_recv().is_err());
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_pair_deferral_does_not_lift_a_computer_wide_hold() {
        let root = std::env::temp_dir().join(format!("codync-network-holds-{}", wire::random_hex(8)));
        let (desk, mut inbox, laptop) = desk_and_laptop(&root, &["reviewer".into(), "writer".into()]).await;
        let lead = || "lead@desk".parse().unwrap();
        let request = wire::random_hex(12);
        desk.still_asks(&request, "lead", "laptop");
        for n in 0..5 {
            let progress = Letter::new("reviewer", lead(), n.to_string());
            assert_eq!(laptop.send(progress).await.unwrap(), Sent::Delivered);
            inbox.try_recv().unwrap();
        }
        {
            let mut guard = locked(&desk.inner.guard);
            let now = Instant::now();
            while guard.room(laptop.id(), now).is_ok() {
                guard.took(laptop.id());
            }
        }
        let first = Letter::new("writer", lead(), "first");
        let answer = Letter::new("reviewer", lead(), "done").reply_to(request).meta(json!({"codync":"answered"}));
        // An attempt would immediately refuse this address, even at the computer limit.
        let last = Letter::new("writer", "missing@desk".parse().unwrap(), "last");
        let last_id = last.id.clone();
        for letter in [first, answer, last] {
            laptop.inner.queue(desk.id(), letter.seal(wire::now_ms())).unwrap();
        }
        laptop.inner.drain(desk.id()).await;
        assert!(laptop.puts_off("desk").unwrap().contains("pair"));
        assert!(laptop.forget(&last_id), "the computer hold still keeps ordinary letters queued");
        assert!(inbox.try_recv().is_err());
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    /// An agent's name is what its computer says: a computer can't go on past its share by giving new ones. What it was
    /// asked still comes back.
    #[tokio::test]
    async fn a_computer_has_a_budget_over_all_its_agents() {
        let root = std::env::temp_dir().join(format!("codync-network-budget-{}", wire::random_hex(8)));
        let names: Vec<String> = (0..130).map(|n| format!("bot-{n}")).collect();
        let (desk, mut inbox, laptop) = desk_and_laptop(&root, &names).await;
        let lead = || "lead@desk".parse().expect("an address");
        // No one reads the laptop's inbox here; the letters are asked all the same.
        let mut asked = Vec::new();
        for text in ["ready?", "and now?"] {
            let question = Letter::new("lead", "bot-0@laptop".parse().expect("an address"), text);
            asked.push(question.id.clone());
            let _ = desk.send(question).await;
        }
        let [first, second] = asked.try_into().expect("two questions");
        let mut taken = 0;
        for name in &names {
            let sent = laptop.send(Letter::new(name.as_str(), lead(), "hi")).await.expect("taken, or waits");
            taken += usize::from(sent == Sent::Delivered);
            while inbox.try_recv().is_ok() {}
        }
        // A slow run earns a few more; never one for every name. The others wait there.
        assert!((100..125).contains(&taken), "{taken} taken");
        // The sender hears why. The budget may have room for one of the two by now, never for both.
        let mut why = Vec::new();
        for name in ["bot-1", "bot-2"] {
            let letter = Letter::new(name, lead(), "still there?").seal(wire::now_ms());
            if let Ok(Response::Later { reason }) = laptop.inner.call(desk.id(), &Request::deliver(letter)).await {
                why.push(reason);
            }
        }
        assert!(why.iter().any(|reason| reason.contains("slow down")), "{why:?}");
        // Past those that wait, also when no more fit.
        let ends = |id: String| Letter::new("bot-0", lead(), "Yes.").reply_to(id).meta(json!({"status": "done"}));
        assert_eq!(laptop.send(ends(first)).await.expect("an answer it was asked for"), Sent::Delivered);
        assert!(laptop.inner.waits_for(desk.id()), "the others still wait");
        while !laptop.inner.full() {
            let another = Letter::new("bot-1", lead(), "hi").seal(wire::now_ms());
            laptop.inner.queue(desk.id(), another).expect("room");
        }
        // Nothing is awaited since it filled up, so the budget can't have made room.
        let more = Letter::new("bot-1", lead(), "one more").seal(wire::now_ms());
        let said = format!("{:#}", laptop.inner.queue(desk.id(), more).expect_err("no more fit"));
        assert!(said.contains("too many letters") && !said.contains("away"), "the desk answers: {said}");
        assert_eq!(laptop.send(ends(second)).await.expect("the other answer"), Sent::Delivered);
        for node in [&desk, &laptop] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// A computer that isn't a member hears why, however much it says; a large request is not even read as one.
    #[tokio::test]
    async fn a_computer_outside_the_network_may_only_ask_to_join() {
        let root = std::env::temp_dir().join(format!("codync-network-outside-{}", wire::random_hex(8)));
        let (desk, _inbox, laptop) = desk_and_laptop(&root, &["reviewer".into()]).await;
        let (other, _) = Node::start(&root.join("other"), &Connector::Private).await.expect("start other");
        let conn = crate::node::conns::dial(&other.inner.endpoint, desk.inner.endpoint.addr()).await.expect("connect");
        let invite = wire::Ticket::decode(&desk.invite().expect("invite")).expect("an invite");
        let join = |name: String| Request::Join { network: invite.network, secret: invite.secret.clone(), name };
        for (padding, reason) in [(10, "is 1–40 characters"), (100_000, "not a member")] {
            let answer = wire::call(&conn, &join("x".repeat(40 + padding))).await.expect("an answer");
            assert!(matches!(&answer, Response::Refused { reason: said } if said.contains(reason)), "{padding}");
        }
        assert!(matches!(wire::call(&conn, &join("other".into())).await, Ok(Response::Welcome { .. })));
        for node in [&desk, &laptop, &other] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
