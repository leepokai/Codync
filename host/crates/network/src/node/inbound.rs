//! What this computer answers: joins, hellos and letters for its agents.

use super::{Inner, Joiner, check_name, locked, remember};
use crate::guard::digest;
use crate::reach::Reach;
use crate::roster::Change;
use crate::rules::{self, Access};
use crate::types::Message;
use crate::wire::{self, CloudMember, Envelope, Request, Response};
use anyhow::{Result, anyhow, bail};
use iroh::EndpointId;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use std::fmt;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Instant;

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
    let request: Request = wire::read(&mut recv).await?;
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
    async fn answer(self: &Arc<Self>, peer: EndpointId, request: Request) -> Response {
        if let Request::Join { network, secret, name } = request {
            return self.admit(peer, &network, &secret, &name).unwrap_or_else(|e| refuse(format!("{e:#}")));
        }
        let Ok(roster) = self.roster() else { return refuse("this computer isn't in a network") };
        if roster.is_removed(&peer) {
            return refuse("this computer was removed from the network");
        }
        if !roster.is_member(&peer) {
            return refuse("not a member of this network");
        }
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
        if let Err(reason) = locked(&self.guard).admit(pair.clone(), said, Instant::now()) {
            return refuse(reason);
        }
        // An answer that says how the request ended (`meta`) is the last one past the rules.
        let ended = envelope.reply_to.clone().filter(|_| answers && envelope.meta.is_some());
        // A recipient can reply as soon as delivery wakes it, before the handoff returns.
        // Keep this bounded metadata even on failure: a harness may already have seen the letter.
        self.heard(&envelope.id, envelope.hops);
        let handed_over = self.hand_over(&reach, envelope.open(name(&peer), access)).await;
        match handed_over {
            Ok(()) => {
                remember(&mut locked(&self.taken), key, TAKEN_MAX);
                if let Some(request) = ended {
                    locked(&self.asked).retain(|(sent, to, _)| *sent != request || *to != peer);
                }
                Response::Stored
            }
            Err(e) => {
                // Not delivered, so the same words may come again.
                locked(&self.guard).forget(&pair);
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
    use std::sync::Mutex;
    use std::task::{Context, Wake, Waker};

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
        let mut context = Context::from_waker(&waker);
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
}
