//! One computer on the network: its iroh endpoint, its roster and the agents it offers.

mod asked;
mod calls;
mod conns;
mod directory;
mod endpoint;
mod hello;
mod inbound;
mod outbox;
mod relay;
mod sleep;

use crate::guard::Guard;
use crate::reach::{Held, Reach};
use crate::roster::{self, Change, Role, Roster};
use crate::rules::{self, Rule};
use crate::types::{Address, Connector, Letter, Message, Peer, PeerOffer, Refused, Sent};
use crate::wire::{self, ALPN, Agent, CloudMember, Request, Response, Ticket};
use anyhow::{Context, Result, anyhow, bail};
use iroh::endpoint::Connection;
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointId, RelayUrl};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};

pub use calls::{AWAY_WITHIN, Call, CallError, Calling, Frame, IncomingCall};
pub use outbox::{LETTER_WAITS, Went};
pub use sleep::{SILENCE, Woke};

/// How long an invite stays good.
pub const INVITE_FOR: Duration = Duration::from_hours(1);
const INBOX_SIZE: usize = 256;
/// A sender that knows this reason can keep draining unrelated letters on the same connection.
const PAIR_BUSY: &str = "this pair of agents is at its message limit; the final reply will retry";
/// Letters whose handoff count a reply may need, and requests an answer may come back to, newest kept.
const HEARD_MAX: usize = 1000;

pub struct Node {
    inner: Arc<Inner>,
    router: Router,
}

/// An invite out: until when it works, and what it is for.
struct Invited {
    until: Instant,
    joiner: Joiner,
}

/// What joins with an invite.
enum Joiner {
    /// One of the user's own computers, as far as anyone said.
    Own,
    Cloud {
        provider: Option<String>,
    },
}

struct Inner {
    endpoint: Endpoint,
    /// The relay of the user's own this computer uses, and then no other ([`Inner::by_own_relay`]).
    relay: Option<RelayUrl>,
    dir: PathBuf,
    roster: Mutex<Option<Roster>>,
    agents: Mutex<Vec<(Agent, Reach)>>,
    /// This start of the node, and how many offers it has made since ([`wire::Edition`]).
    run: String,
    offers: AtomicU64,
    /// It offers and reads as an older version does ([`Node::go_as_older`]).
    #[cfg(any(test, feature = "test-support"))]
    older: AtomicBool,
    /// Names the app also sends as without offering them (`set_senders`).
    senders: Mutex<Vec<String>>,
    /// The app offered its agents since the node started: until then, letters wait at the sender.
    ready: AtomicBool,
    /// The handoff count of letters taken here, by id, so a reply carries the chain on.
    heard: Mutex<VecDeque<(String, u8)>>,
    /// What each other computer offered when it last said ([`Node::set_peer_offers`]), and whether it answers.
    seen: Mutex<HashMap<EndpointId, directory::Seen>>,
    invites: Mutex<HashMap<String, Invited>>,
    /// The members known for cloud computers, by key ([`Node::set_clouds`]); this one too when it is one.
    clouds: Mutex<HashMap<EndpointId, CloudMember>>,
    guard: Mutex<Guard>,
    held: Mutex<Held>,
    /// Letters already taken, so a sender's retry isn't delivered twice.
    taken: Mutex<VecDeque<String>>,
    /// Who may write to this computer's agents (`rules`).
    rules: Mutex<Vec<Rule>>,
    /// What a sender no rule matches gets ([`Node::set_default_access`]).
    default_access: Mutex<rules::Access>,
    /// Requests this computer sent. That computer's answer to the agent that asked passes the rules.
    asked: Mutex<asked::Requests>,
    outbox: Mutex<Vec<outbox::Queued>>,
    /// Why a computer that answers put off the last letter it was sent ([`Node::puts_off`]).
    put_off: Mutex<HashMap<EndpointId, String>>,
    deferred_answer: AtomicBool,
    /// How the letters that waited went, newest kept ([`outbox`]).
    went: Mutex<VecDeque<(String, Went)>>,
    inbox: mpsc::Sender<Message>,
    /// The open connection to each other computer, whichever side opened it ([`conns`]).
    conns: Mutex<HashMap<EndpointId, Connection>>,
    /// One connection attempt at a time per computer.
    dialing: Mutex<HashMap<EndpointId, Arc<tokio::sync::Mutex<()>>>>,
    /// Held while the letters waiting for a computer go, so two flushes never send them at once ([`outbox`]).
    lanes: Mutex<HashMap<EndpointId, Arc<tokio::sync::Mutex<()>>>>,
    /// The command an agent the network knocks on runs to answer.
    reply_command: Mutex<String>,
    /// What the app calls this network; invites carry it (`set_network_name`).
    network_name: Mutex<Option<String>>,
    /// Where calls from other computers go, once the app takes them ([`Node::calls`]).
    calls: Mutex<Option<mpsc::Sender<IncomingCall>>>,
    /// The calls running here, by caller and id, each with its cancel switch.
    running: Mutex<HashMap<(EndpointId, String), watch::Sender<bool>>>,
    /// Calls going either way on each connection (by its stable id), which a stale letter doesn't close.
    live_calls: Mutex<HashMap<usize, usize>>,
    /// Ticks when the members, their roles or names, or what the others offer or whether they
    /// answer, change.
    changed: watch::Sender<()>,
    /// The last time it woke from sleep ([`Node::woke`]).
    woke: watch::Sender<Option<Woke>>,
}

#[expect(clippy::disallowed_methods, reason = "the one place this crate locks, recovering a poisoned lock")]
fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Node {
    /// Starts this computer's node. State (its key and the roster) lives in `dir`. Messages for
    /// agents the app delivers to ([`Reach::App`]) come out of the returned inbox.
    pub async fn start(dir: &Path, connector: &Connector) -> Result<(Self, mpsc::Receiver<Message>)> {
        std::fs::create_dir_all(dir)?;
        let key = endpoint::load_key(dir)?;
        let mut roster = Roster::load(dir)?;
        // Removals from before the owner settled them.
        if let Some(roster) = roster.as_mut()
            && roster.settle_removed(&key)
        {
            roster.save(dir)?;
        }
        let endpoint = endpoint::bind(dir, key, connector).await?;
        let (tx, rx) = mpsc::channel(INBOX_SIZE);
        let inner = Arc::new(Inner {
            endpoint: endpoint.clone(),
            relay: relay::own_relay(connector)?,
            dir: dir.to_path_buf(),
            roster: Mutex::new(roster),
            agents: Mutex::default(),
            run: wire::random_hex(8),
            offers: AtomicU64::new(0),
            #[cfg(any(test, feature = "test-support"))]
            older: AtomicBool::new(false),
            senders: Mutex::default(),
            ready: AtomicBool::new(false),
            heard: Mutex::default(),
            seen: Mutex::default(),
            invites: Mutex::default(),
            clouds: Mutex::default(),
            guard: Mutex::default(),
            held: Mutex::default(),
            taken: Mutex::default(),
            rules: Mutex::default(),
            default_access: Mutex::new(rules::Access::Allow),
            asked: Mutex::default(),
            outbox: Mutex::default(),
            put_off: Mutex::default(),
            deferred_answer: AtomicBool::new(false),
            went: Mutex::default(),
            inbox: tx,
            conns: Mutex::default(),
            dialing: Mutex::default(),
            lanes: Mutex::default(),
            reply_command: Mutex::new("codync-network".into()),
            network_name: Mutex::default(),
            calls: Mutex::default(),
            running: Mutex::default(),
            live_calls: Mutex::default(),
            changed: watch::Sender::new(()),
            woke: watch::Sender::default(),
        });
        let router = Router::builder(endpoint).accept(ALPN, inbound::Handler(inner.clone())).spawn();
        endpoint::settle(&inner.endpoint, connector).await;
        inner.locate(inner.endpoint.addr())?;
        tokio::spawn(outbox::retry_loop(Arc::downgrade(&inner), sleep::Clocks::now));
        tokio::spawn(endpoint::follow_addr(Arc::downgrade(&inner), inner.endpoint.watch_addr()));
        Ok((Self { inner, router }, rx))
    }

    pub fn id(&self) -> EndpointId {
        self.inner.endpoint.id()
    }

    /// This computer's name, once it is in a network.
    pub fn name(&self) -> Option<String> {
        locked(&self.inner.roster).as_ref().map(|r| r.name(&self.id()))
    }

    /// The network's id (its root key), once this computer is in one.
    pub fn network_id(&self) -> Option<String> {
        locked(&self.inner.roster).as_ref().map(|r| r.network.to_string())
    }

    pub fn role(&self) -> Option<Role> {
        locked(&self.inner.roster).as_ref().and_then(|r| r.role(&self.id()))
    }

    /// Starts a new network with this computer as its owner. Returns the recovery code: show it
    /// once; it is kept nowhere.
    pub fn create(&self, name: &str) -> Result<String> {
        let mut roster = locked(&self.inner.roster);
        if roster.is_some() {
            bail!("this computer is already in a network");
        }
        let key = self.inner.endpoint.secret_key();
        let (new, root) = Roster::create(key, check_name(name)?, self.inner.endpoint.addr(), wire::now_ms());
        self.inner.save(&new)?;
        *roster = Some(new);
        Ok(roster::recovery_code(&root))
    }

    /// A one-time invite for another computer, good for an hour while this one stays on.
    pub fn invite(&self) -> Result<String> {
        self.invite_for(Joiner::Own)
    }

    /// An invite for a cloud computer at `provider` (its name, when known): whoever joins with it is known for one here,
    /// and by every member this computer tells.
    pub fn invite_cloud(&self, provider: Option<String>) -> Result<String> {
        self.invite_for(Joiner::Cloud { provider })
    }

    fn invite_for(&self, joiner: Joiner) -> Result<String> {
        let roster = self.inner.roster()?;
        if !roster.role(&self.id()).is_some_and(Role::invites) {
            bail!("only the owner and admins can invite computers");
        }
        let secret = wire::random_hex(16);
        locked(&self.inner.invites).insert(secret.clone(), Invited { until: Instant::now() + INVITE_FOR, joiner });
        let name = locked(&self.inner.network_name).clone();
        Ticket { network: roster.network, secret, addr: self.inner.endpoint.addr(), name }.encode()
    }

    pub async fn join(&self, ticket: &str, name: &str) -> Result<()> {
        if locked(&self.inner.roster).is_some() {
            bail!("this computer is already in a network");
        }
        let ticket = Ticket::decode(ticket)?;
        let request = Request::Join { network: ticket.network, secret: ticket.secret, name: check_name(name)? };
        let at_a_relay = ticket.addr.relay_urls().next().is_some();
        let addr = self.inner.by_own_relay(ticket.addr);
        // It can't connect here itself, as a member would: it doesn't know this computer yet.
        let no_answer = if at_a_relay && addr.relay_urls().next().is_none() {
            "the inviting computer uses another relay and didn't answer directly; join with the relay it uses, \
             or from the same network or VPN"
        } else {
            "the inviting computer didn't answer; is it on?"
        };
        let conn = conns::dial(&self.inner.endpoint, addr).await.context(no_answer)?;
        let answer = conns::ask(&conn, &request).await;
        conn.close(0u32.into(), b"done");
        match answer? {
            Response::Welcome { roster } if roster.network == ticket.network => {
                let mut roster = roster.verified();
                if !roster.is_member(&self.id()) {
                    bail!("the inviting computer gave an unexpected answer");
                }
                // Where this computer is; nothing to add when it knows no address yet.
                let addr = self.inner.endpoint.addr();
                let _ = roster.sign(
                    self.inner.endpoint.secret_key(),
                    wire::now_ms(),
                    Change::Locate { addr: roster::bounded_addr(addr) },
                );
                // Held across saving and keeping it, so whoever `changes` wakes sees it.
                let mut guard = locked(&self.inner.roster);
                self.inner.save(&roster)?;
                *guard = Some(roster);
                drop(guard);
                // Before the app offers its agents, a hello would tell the others it offers none
                // (and could land after the one that does): the first `set_agents` says it.
                if self.inner.ready.load(Ordering::Acquire) {
                    self.inner.clone().hello_all();
                }
                Ok(())
            }
            Response::Refused { reason } => bail!("{reason}"),
            _ => bail!("the inviting computer gave an unexpected answer"),
        }
    }

    /// Takes a computer out of the network for good. `cascade` also voids every computer it
    /// admitted: for one that was stolen.
    pub fn remove(&self, computer: &str, cascade: bool) -> Result<()> {
        let id = self.inner.member(computer)?;
        if id == self.id() {
            bail!("a computer can't remove itself; remove it from another one");
        }
        self.inner.change(Change::Remove { id, cascade }, "only the owner removes admins; admins remove members")
    }

    /// The owner makes a computer an admin: it can invite and remove members.
    pub fn promote(&self, computer: &str) -> Result<()> {
        let id = self.inner.member(computer)?;
        self.inner.change(Change::Promote { id }, "only the owner promotes computers")
    }

    /// Makes this computer the owner with the network's recovery code, for when the owner was
    /// lost. Remove the old one afterwards.
    pub fn recover(&self, code: &str) -> Result<()> {
        let root = roster::root_from_code(code)?;
        let mut guard = locked(&self.inner.roster);
        let roster = guard.as_mut().ok_or_else(|| anyhow!("this computer isn't in a network"))?;
        if root.public() != roster.network {
            bail!("that recovery code is for another network");
        }
        let name = roster.name(&self.id());
        roster.sign(&root, wire::now_ms(), Change::Owner { id: self.id(), name })?;
        self.inner.save(roster)?;
        drop(guard);
        self.inner.clone().hello_all();
        Ok(())
    }

    /// What this computer offers. The first call opens it to letters, and the others hear at once
    /// (the hello that catches up with them, which a computer that was off may need for a removal it
    /// missed), so what waited for it while it started comes now.
    pub fn set_agents(&self, agents: impl IntoIterator<Item = (Agent, Reach)>) {
        let before = self.inner.offered();
        // A session the network knocks on is the kind its harness is, whatever the app said.
        let agents = agents.into_iter().map(|(mut agent, reach)| {
            if let Some(kind) = reach.kind() {
                agent.kind = kind;
            }
            (agent, reach)
        });
        *locked(&self.inner.agents) = agents.collect();
        if self.inner.offered() != before {
            self.inner.changed.send_replace(());
        }
        if !self.inner.ready.swap(true, Ordering::AcqRel) {
            self.inner.clone().hello_all();
        }
    }

    /// Names the app sends letters as without offering them to the network: a hosted assistant that
    /// asks agents elsewhere but can't be asked itself. Answers to its letters still come back.
    pub fn set_senders(&self, senders: impl IntoIterator<Item = String>) {
        *locked(&self.inner.senders) = senders.into_iter().collect();
    }

    /// Who on the other computers may write to this computer's agents, the first match deciding.
    /// Answers to this computer's own letters always pass, so a rule added while a request runs
    /// doesn't strand it.
    pub fn set_rules(&self, rules: Vec<Rule>) -> Result<()> {
        rules::check_all(&rules)?;
        *locked(&self.inner.rules) = rules;
        Ok(())
    }

    pub fn rules(&self) -> Vec<Rule> {
        locked(&self.inner.rules).clone()
    }

    /// What a sender no rule matches gets: `Allow` unless the app sets another (a Codync host sets `Auto`). Only an
    /// app that holds its agents to a ceiling should set `Auto` or `Ask`: a letter under one to a session the network
    /// knocks on is refused.
    pub fn set_default_access(&self, access: rules::Access) {
        *locked(&self.inner.default_access) = access;
    }

    /// The members known for cloud computers from before (as [`Node::clouds`] answered); this computer names itself here
    /// when it is one. Others learn of them with its next hello.
    pub fn set_clouds(&self, clouds: Vec<CloudMember>) {
        *locked(&self.inner.clouds) = clouds.into_iter().map(|c| (c.id, c)).collect();
    }

    /// The members this computer knows for cloud computers: those it let in as ones, and what the members said of
    /// themselves or of each other. A change to them is a change of the node.
    pub fn clouds(&self) -> Vec<CloudMember> {
        locked(&self.inner.clouds).values().cloned().collect()
    }

    /// What the other members offered before, as the app kept it ([`Node::peer_offers`]): one that doesn't answer is
    /// listed with that, or with nothing where `offers` lacks it. One that answers says it itself.
    pub fn set_peer_offers(&self, offers: Vec<PeerOffer>) {
        self.inner.set_peer_offers(offers);
    }

    /// What each other member offered when it last said, if only no agents; one never heard from isn't in it. A change to
    /// these is a change of the node.
    pub fn peer_offers(&self) -> Vec<PeerOffer> {
        self.inner.peer_offers()
    }

    pub fn default_access(&self) -> rules::Access {
        *locked(&self.inner.default_access)
    }

    /// What the app calls this network (`home`, `work`) when a computer is in several: the invites
    /// it makes carry the name, so the computer that joins can call it the same ([`crate::read_invite`]).
    pub fn set_network_name(&self, name: Option<String>) {
        *locked(&self.inner.network_name) = name;
    }

    /// The command agents the network knocks on run to reply (default `codync-network`).
    pub fn set_reply_command(&self, command: impl Into<String>) {
        *locked(&self.inner.reply_command) = command.into();
    }

    /// Every computer in the network, asked now for what it offers.
    pub async fn peers(&self) -> Result<Vec<Peer>> {
        self.inner.roster()?;
        self.inner.hello_each(self.inner.others()).await;
        Ok(self.directory())
    }

    /// Every computer in the network, as last heard, without asking anyone.
    pub fn directory(&self) -> Vec<Peer> {
        self.inner.directory()
    }

    /// Changes whenever what [`Node::directory`] shows does: a computer joins or leaves, a role
    /// or name changes, another computer offers different agents, or it starts or stops
    /// answering. Ticks only; read the directory for what changed.
    pub fn changes(&self) -> watch::Receiver<()> {
        self.inner.changed.subscribe()
    }

    /// Changes each time this computer wakes from sleep and lets the connections it kept go, and says what that cut.
    /// None until the first time.
    pub fn woke(&self) -> watch::Receiver<Option<Woke>> {
        self.inner.woke.subscribe()
    }

    /// Where a bare agent name or a full `agent@computer` points: this computer first, then the
    /// directory. Refuses a name more than one computer has, naming them.
    pub fn resolve(&self, name: &str) -> Result<Address> {
        self.inner.resolve(name)
    }

    /// Sends a letter from one of the agents this computer offers. An answer (`reply_to`) may also
    /// come from one it no longer offers: renamed or gone while it worked, it still says how it ended.
    pub async fn send(&self, letter: Letter) -> Result<Sent> {
        let sender = |from: &str| {
            self.inner.offered().iter().any(|a| a.id == from) || locked(&self.inner.senders).iter().any(|s| s == from)
        };
        if letter.reply_to.is_none() && !sender(&letter.from) {
            bail!("{} isn't one of this computer's agents", letter.from);
        }
        // A reply carries on the chain of the letter it answers (one more handoff).
        let mut letter = letter;
        if letter.hops == 0
            && let Some(hops) = letter.reply_to.as_deref().and_then(|id| self.inner.hops_of(id))
        {
            letter.hops = hops.saturating_add(1);
        }
        let roster = locked(&self.inner.roster).clone();
        let id = match &roster {
            None => self.id(),
            Some(r) => {
                r.find(&letter.to.computer).ok_or_else(|| anyhow!("no computer called {}", letter.to.computer))?
            }
        };
        let local = id == self.id();
        let envelope = letter.seal(wire::now_ms());
        wire::check(&envelope)?;
        // A request, which an answer may come back to past the other computer's rules.
        if !local && envelope.wake && envelope.reply_to.is_none() {
            locked(&self.inner.asked).add(&envelope.id, id, &envelope.from, wire::now_ms());
        }
        let name = |id: &EndpointId| roster.as_ref().map_or_else(|| "this computer".into(), |r| r.name(id));
        let refused = |reason: String| Err(Refused { computer: name(&id), reason }.into());
        if local {
            return match self.inner.take(id, envelope).await {
                Response::Stored => Ok(Sent::Delivered),
                Response::Refused { reason } => refused(reason),
                Response::Later { reason } => bail!("{reason}"),
                _ => bail!("{} gave an unexpected answer", name(&id)),
            };
        }
        // After the letters still waiting for that computer, never before them: it joins them at once (so a newer one
        // can't pass it, and Stop can still take it back), then waits its turn to send them, and hears how it went.
        if self.inner.waits_before(id, &envelope) {
            let letter = envelope.id.clone();
            let lane = self.inner.lane(id);
            // A full outbox makes room first: the older letters go, then this one joins what still waits.
            let early = if self.inner.full() {
                let turn = lane.clone().lock_owned().await;
                self.inner.drain(id).await;
                Some(turn)
            } else {
                None
            };
            // Still full: an answer that ends a request needs no room where only the others have to wait.
            if early.is_none() || !envelope.ends_request() || !self.inner.full() {
                self.inner.queue(id, envelope)?;
                let _in_order = match early {
                    Some(turn) => turn,
                    None => lane.lock_owned().await,
                };
                self.inner.drain(id).await;
                return match self.inner.went(&letter) {
                    Some(Went::Taken) => Ok(Sent::Delivered),
                    Some(Went::Refused(reason)) => refused(reason),
                    // Still waiting (that computer is away again, or puts it off), or taken back.
                    Some(Went::Expired) | None => Ok(Sent::Queued),
                };
            }
        }
        match self.inner.deliver(id, envelope.clone()).await {
            Ok(Response::Stored) => Ok(Sent::Delivered),
            Ok(Response::Refused { reason }) => refused(reason),
            Ok(Response::Later { reason }) => {
                tracing::debug!(to = %name(&id), reason, "queued for a computer that puts it off");
                self.inner.queue(id, envelope)?;
                Ok(Sent::Queued)
            }
            Ok(_) => bail!("{} gave an unexpected answer", name(&id)),
            Err(e) => {
                tracing::debug!(to = %name(&id), error = format!("{e:#}"), "queued for a computer that is away");
                self.inner.queue(id, envelope)?;
                Ok(Sent::Queued)
            }
        }
    }

    /// Request `id`, which the app sent `computer` as `from` before this node started, still waits for its answer: that
    /// passes the rules as an answer to a letter sent since does, `from` offered or not. Said before the first
    /// [`Node::set_agents`], from which on letters come in.
    pub fn still_asks(&self, id: &str, from: &str, computer: &str) {
        // One that left the network answers nothing.
        if let Ok(peer) = self.inner.member(computer) {
            locked(&self.inner.asked).add(id, peer, from, wire::now_ms());
        }
    }

    /// Whether the computer called `computer` can read a letter that carries a level ([`Letter::level`]), as far as it
    /// said. One that can't never takes such a letter.
    pub fn reads_levels(&self, computer: &str) -> bool {
        self.inner.member(computer).ok().is_none_or(|id| self.inner.reads_levels(&id))
    }

    /// From now on offers its agents, and takes letters, as a computer from before letters carried a level does
    /// ([`Self::reads_levels`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn go_as_older(&self) {
        self.inner.older.store(true, Ordering::Relaxed);
    }

    /// Takes back letter `id` while it still waits ([`Sent::Queued`]): what it asked was given up. False when
    /// it isn't waiting (it went). One being sent at this moment, as that computer answers again, may still arrive.
    pub fn forget(&self, id: &str) -> bool {
        self.inner.unqueue(id)
    }

    /// How letter `id` went, which waited ([`Sent::Queued`]), told once: none while it
    /// still waits, or once it was taken back ([`Node::forget`]).
    pub fn went(&self, id: &str) -> Option<Went> {
        self.inner.went(id)
    }

    /// Why the computer called `computer` put off the last letter it was sent, though it answers: too many came from here,
    /// or it is still starting. None when it is away. Says why a letter waits right after it was [`Sent::Queued`].
    pub fn puts_off(&self, computer: &str) -> Option<String> {
        let id = self.inner.member(computer).ok()?;
        locked(&self.inner.put_off).get(&id).cloned()
    }

    /// Whether a verified final reply waited for pair capacity since the last check.
    pub fn take_deferred_answer(&self) -> bool {
        self.inner.deferred_answer.swap(false, Ordering::Relaxed)
    }

    /// Stops answering and closes the endpoint (leaving a network, or quitting).
    pub async fn shutdown(&self) {
        let _ = self.router.shutdown().await;
    }
}

impl Inner {
    fn roster(&self) -> Result<Roster> {
        locked(&self.roster).clone().ok_or_else(|| anyhow!("this computer isn't in a network yet"))
    }

    fn me(&self) -> EndpointId {
        self.endpoint.id()
    }

    /// Whether a letter from `peer` answers a request this computer sent there, from the agent
    /// the letter is for.
    pub(super) fn answers(&self, peer: EndpointId, envelope: &wire::Envelope) -> bool {
        let Some(id) = envelope.reply_to.as_deref() else { return false };
        locked(&self.asked).answers(id, peer, &envelope.to, wire::now_ms())
    }

    fn hops_of(&self, letter: &str) -> Option<u8> {
        locked(&self.heard).iter().rev().find(|(id, _)| id == letter).map(|(_, hops)| *hops)
    }

    fn heard(&self, letter: &str, hops: u8) {
        remember(&mut locked(&self.heard), (letter.to_owned(), hops), HEARD_MAX);
    }

    fn offered(&self) -> Vec<Agent> {
        locked(&self.agents).iter().map(|(agent, _)| agent.clone()).collect()
    }

    /// What this computer offers, for a hello. Counted under the agents' lock, so a later count never carries an
    /// older list.
    fn offer(&self) -> wire::Offer {
        let agents = locked(&self.agents);
        let count = self.offers.fetch_add(1, Ordering::Relaxed);
        let edition = Some(wire::Edition { run: self.run.clone(), count });
        #[cfg(any(test, feature = "test-support"))]
        let edition = edition.filter(|_| !self.older.load(Ordering::Relaxed));
        let clouds = locked(&self.clouds).values().cloned().collect();
        wire::Offer { agents: agents.iter().map(|(agent, _)| agent.clone()).collect(), edition, clouds }
    }

    fn member(&self, computer: &str) -> Result<EndpointId> {
        self.roster()?.find(computer).ok_or_else(|| anyhow!("no computer called {computer}"))
    }

    /// Signs `change` as this computer, saves it and tells the others.
    fn change(self: &Arc<Self>, change: Change, refused: &str) -> Result<()> {
        let mut guard = locked(&self.roster);
        let roster = guard.as_mut().ok_or_else(|| anyhow!("this computer isn't in a network"))?;
        roster.sign(self.endpoint.secret_key(), wire::now_ms(), change).map_err(|_| anyhow!("{refused}"))?;
        self.save(roster)?;
        drop(guard);
        self.clone().hello_all();
        Ok(())
    }

    /// Keeps `roster` on disk and tells whoever watches [`Node::changes`]. Callers hold the roster
    /// lock until `roster` is the one kept in memory, so a watcher woken here reads it.
    fn save(&self, roster: &Roster) -> Result<()> {
        roster.save(&self.dir)?;
        self.close_outsiders(roster);
        self.changed.send_replace(());
        Ok(())
    }
}

fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 40 || name.contains(roster::NOT_IN_NAMES) {
        bail!("a computer's name is 1–40 characters, without spaces, /, @ or .");
    }
    // A rule reads `*` as every computer, and one with a line break or a character nobody sees couldn't be named in a
    // rule, or would read as another computer's.
    if name == rules::ANY || name.contains(|c: char| c.is_whitespace() || is_unseen(c)) {
        bail!("a computer's name has only characters that show, and isn't *");
    }
    Ok(name.into())
}

/// Whether `c` doesn't show: a control character, one that takes no room or turns the text around it (Unicode's
/// default ignorable ones), or a blank that isn't whitespace. A name that has one can read as another.
pub fn is_unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            u32::from(c),
            0x00AD
                | 0x034F
                | 0x061C
                | 0x115F..=0x1160
                | 0x17B4..=0x17B5
                | 0x180B..=0x180F
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x206F
                | 0x2800
                | 0x3164
                | 0xFE00..=0xFE0F
                | 0xFEFF
                | 0xFFA0
                | 0xFFF0..=0xFFFB
                | 0x1D173..=0x1D17A
                | 0xE0000..=0xE0FFF
        )
}

/// Keeps `item` in a list of the newest `max`.
fn remember<T>(list: &mut VecDeque<T>, item: T, max: usize) {
    if list.len() >= max {
        list.pop_front();
    }
    list.push_back(item);
}

#[cfg(test)]
mod start_tests;

#[cfg(test)]
mod reporting_tests {
    use super::*;

    #[tokio::test]
    async fn only_verified_pair_deferrals_are_reported_and_each_sweep_clears_them() {
        let dir = std::env::temp_dir().join(format!("codync-network-metrics-{}", wire::random_hex(8)));
        let (node, _inbox) = Node::start(&dir, &Connector::Private).await.unwrap();
        node.set_agents([testing::agent("lead")]);
        node.set_default_access(crate::Access::Allow);
        let peer = iroh::SecretKey::generate().public();
        let send = |body: String| Letter::new("writer", node.resolve("lead").unwrap(), body);
        for n in 0..5 {
            assert!(matches!(node.inner.take(peer, send(n.to_string()).seal(wire::now_ms())).await, Response::Stored));
        }
        let request = wire::random_hex(12);
        let reply = || {
            send("done".into())
                .reply_to(request.clone())
                .meta(serde_json::json!({"codync":"answered"}))
                .seal(wire::now_ms())
        };
        assert!(matches!(node.inner.take(peer, reply()).await, Response::Refused { .. }));
        assert!(!node.take_deferred_answer());
        locked(&node.inner.asked).add(&request, peer, "lead", wire::now_ms());
        assert!(matches!(node.inner.take(peer, reply()).await, Response::Later { .. }));
        assert!(node.take_deferred_answer());
        assert!(!node.take_deferred_answer());
        node.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod name_tests {
    use super::check_name;

    #[test]
    fn a_computers_name_shows_whole_and_is_never_everyones() {
        for name in ["laptop", "Kevin's-mac", "書房"] {
            assert_eq!(check_name(name).expect("a name"), name);
        }
        for name in [
            "*",
            "a\nb",
            "a\tb",
            "x\u{202e}y",
            "lap\u{200b}top",
            "laptop\u{3164}",
            "laptop\u{2800}",
            "laptop\u{e0041}",
            "",
        ] {
            check_name(name).expect_err("no name for a computer");
        }
    }
}

#[cfg(test)]
mod testing {
    use crate::reach::Reach;
    use crate::wire::{Agent, AgentKind};
    use std::time::Duration;

    /// An agent the app takes letters for.
    pub(super) fn agent(id: &str) -> (Agent, Reach) {
        (Agent { id: id.into(), name: id.into(), about: String::new(), kind: AgentKind::Codync }, Reach::App)
    }

    /// Waits up to 10 s until `done`.
    pub(super) async fn until(what: &str, done: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting until {what}"));
    }
}
