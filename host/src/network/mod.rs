//! This computer on codync-network: the user's other computers and the bots on them.
//!
//! A computer can be in several networks (`home`, `work`). Each one has its own node, with its
//! own key, roster, connector and rules, in its own folder, so the networks stay apart: members of
//! one can't tell this computer is in another, and nothing one network decides reaches the
//! others. No node runs until the user creates or joins a network. This computer's visible bots
//! are offered in every network, each under one address name (`reviewer`, so `reviewer@desk` from
//! elsewhere, or `reviewer@desk.home` to name the network), and the letters that reach them become
//! bot requests (`chat::team::remote`).

pub mod addresses;
mod api;
pub mod calls;
pub mod cloud;
mod handles;
pub mod offers;
pub(crate) mod saved;
pub mod sessions;

use crate::LockExt;
use crate::hub::Hub;
use anyhow::{Context, Result, anyhow, bail};
use codync_network::{Address, Agent, AgentKind, CloudMember, Connector, Node, Peer, Reach, SILENCE, Woke};
use serde_json::{Map, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use api::{
    create, emit, has, invite, invite_for_cloud, is_in, join, leave, peers, promote, recover, remove, set_rules,
    status, view,
};
pub use handles::{MAX_LEN, MAX_NUMBERED, handle, numbered};

/// Every address name ever given here (name → whom it was given to: [`addresses::Addresses::holder`]).
const KV_HANDLES: &str = "network_handles";
/// How long what the other computers offer is good for before a listing asks them again.
const FRESH_FOR: Duration = Duration::from_mins(1);
/// How long the others have to answer a listing that never heard from them, or a group that gets a bot unknown here.
const FIRST_LOOK: Duration = Duration::from_secs(5);

/// Why what the other computers offer is to be asked again.
enum Due {
    /// Never asked since the host started: a listing waits for the answers.
    First,
    /// Asked more than `FRESH_FOR` ago.
    Again,
}

/// One network this computer is in.
#[derive(Clone)]
pub struct Slot {
    /// Its folder in the data directory, and its id in the API.
    pub id: String,
    /// What the user calls it (`home`), unique on this computer.
    pub name: String,
    pub connector: Connector,
    pub node: Arc<Node>,
}

#[derive(Default)]
pub struct Network {
    /// The first is the default: bare names look there first.
    slots: Mutex<Vec<Slot>>,
    asked: Mutex<Option<Instant>>,
    handles: Mutex<handles::Handles>,
    /// Names this computer sends letters as without offering them (`Node::set_senders`): the cloud
    /// assistant, and agents that aren't bots (`codync-host mcp network`).
    senders: Mutex<BTreeSet<String>>,
    /// The address names of the bots kept off the network (Offered to the network off): they
    /// still message the others and hear back.
    unoffered: Mutex<Vec<String>>,
    /// One change to the saved networks at a time: create, join, leave, rules.
    pub(crate) changing: tokio::sync::Mutex<()>,
    /// Held while what is kept of the other computers' offers is worked out and saved ([`offers`]).
    keeping_offers: Mutex<()>,
    /// The user's computers of which nothing is known were counted in this run ([`offers::count_unknown`]).
    counted_unknown: AtomicBool,
    /// Coding agents' sessions on this computer, with their mail.
    pub sessions: sessions::Sessions,
}

/// Who a `send_message` request is for.
pub enum Recipient {
    /// One of this computer's bots, by id (whether it exists is the caller's to check).
    Here(String),
    There(Target),
}

/// A bot on another computer, and the network the letter goes through.
#[derive(Clone)]
pub struct Target {
    pub network: String,
    pub address: Address,
}

impl Network {
    pub fn slots(&self) -> Vec<Slot> {
        self.slots.locked().clone()
    }

    /// Takes back letter `id` wherever it still waits for a computer that is away, so it never goes
    /// (`Node::forget`). False when it isn't waiting anywhere.
    pub fn take_back(&self, id: &str) -> bool {
        self.slots().iter().any(|s| s.node.forget(id))
    }

    /// A network by its id or its name; the only one when `which` is `None`.
    pub fn slot(&self, which: Option<&str>) -> Result<Slot> {
        let slots = self.slots.locked();
        match which {
            Some(w) => slots.iter().find(|s| s.id == w || s.name.eq_ignore_ascii_case(w)).cloned().ok_or_else(|| {
                let names: Vec<&str> = slots.iter().map(|s| s.name.as_str()).collect();
                anyhow!("no network called {w} here (this computer is in: {})", list(&names))
            }),
            None => match &slots[..] {
                [only] => Ok(only.clone()),
                [] => bail!("this computer isn't in a network: create one or join with an invite"),
                many => {
                    let names: Vec<&str> = many.iter().map(|s| s.name.as_str()).collect();
                    bail!("this computer is in several networks ({}): say which", list(&names))
                }
            },
        }
    }

    /// The address name of one of this computer's bots.
    pub fn handle_of(&self, bot: &str) -> Option<String> {
        self.handles.locked().handle(bot)
    }

    /// This computer's name in its first network, if it is in one.
    pub fn my_name(&self) -> Option<String> {
        self.slots.locked().first().and_then(|s| s.node.name())
    }

    /// The other computers and their bots in every network, as last heard; refreshed in the
    /// background when stale, and waited for (briefly) the first time. A computer in several
    /// networks names each of their computers with the network (`desk.home`).
    pub async fn directory(&self) -> Vec<Peer> {
        let slots = self.slots();
        match self.due() {
            Some(Due::First) => self.ask_others().await,
            Some(Due::Again) => {
                for slot in &slots {
                    let node = slot.node.clone();
                    tokio::spawn(async move { node.peers().await });
                }
            }
            None => {}
        }
        let several = slots.len() > 1;
        slots
            .iter()
            .flat_map(|s| {
                s.node.directory().into_iter().filter(|p| !p.me).map(move |mut p| {
                    // `x@cloud` is always a cloud assistant: a computer called cloud is named with its network.
                    if several || is_cloud(&p.name) {
                        p.name = qualified(&p.name, &s.name);
                    }
                    p
                })
            })
            .collect()
    }

    /// Asks the other computers in every network what they offer now, and waits (briefly) for their answers.
    pub async fn ask_others(&self) {
        let slots = self.slots();
        let asks = slots.iter().map(|s| s.node.peers());
        // No error to handle: each answer is kept as it comes, and a computer that takes longer stays as last heard.
        let _ = tokio::time::timeout(FIRST_LOOK, futures::future::join_all(asks)).await;
    }

    /// Whether what the other computers offer is due to be asked again; counted as asked from now.
    fn due(&self) -> Option<Due> {
        let mut asked = self.asked.locked();
        let due = match *asked {
            None => Due::First,
            Some(at) if at.elapsed() >= FRESH_FOR => Due::Again,
            Some(_) => return None,
        };
        *asked = Some(Instant::now());
        Some(due)
    }

    /// Where `name` points. A bot id or address name of this computer's is here, and so is a bare
    /// name no network offers. `name@computer` is that computer in whichever network has it, and
    /// `name@computer.network` names the network; a bare name one other computer offers is there.
    /// Refuses a name that two networks would both take, naming the full addresses.
    pub fn recipient(&self, name: &str) -> Result<Recipient> {
        let (handle, at) = split_address(name);
        let here = self.handles.locked().bot(handle);
        let local = || Ok(Recipient::Here(here.clone().unwrap_or_else(|| name.to_owned())));
        if at.is_none() && here.is_some() {
            return local();
        }
        let (computer, network) = at.map_or((None, None), |(computer, network)| (Some(computer), network));
        let slots = match network {
            Some(n) => vec![self.slot(Some(n))?],
            None => self.slots(),
        };
        let mut found: Vec<Target> = Vec::new();
        let mut errors = Vec::new();
        for slot in &slots {
            let ask = computer.map_or_else(|| handle.to_owned(), |c| format!("{handle}@{c}"));
            match slot.node.resolve(&ask) {
                Ok(address) if slot.node.name().as_deref() == Some(&address.computer) => return local(),
                Ok(address) => found.push(Target { network: slot.id.clone(), address }),
                Err(error) => errors.push(error),
            }
        }
        match &found[..] {
            [] if computer.is_none() => local(),
            [] => Err(errors.into_iter().next().unwrap_or_else(|| anyhow!("this computer isn't in a network"))),
            [only] => Ok(Recipient::There(only.clone())),
            many => {
                let names: Vec<String> = many.iter().map(|t| self.full_address(t)).collect();
                bail!("more than one network has {name}: {}; use the full address", list(&names))
            }
        }
    }

    /// How a target reads in listings and chats: `agent@computer`, with the network
    /// (`agent@computer.home`) while this computer is in several.
    pub fn address_text(&self, target: &Target) -> String {
        let several = self.slots.locked().len() > 1;
        if several || is_cloud(&target.address.computer) {
            self.full_address(target)
        } else {
            target.address.to_string()
        }
    }

    /// `agent@computer.network`.
    fn full_address(&self, target: &Target) -> String {
        let network = self.slot(Some(&target.network)).map_or_else(|_| target.network.clone(), |s| s.name);
        format!("{}@{}", target.address.agent, qualified(&target.address.computer, &network))
    }

    /// Lets this computer send letters as `name` without offering it, unless a bot goes by it.
    pub fn send_as(&self, name: &str) -> Result<()> {
        if let Some(bot) = self.bot_for(name) {
            bail!("a bot here ({bot}) already goes by {name} on the network: give the agent another name");
        }
        if self.senders.locked().insert(name.to_owned()) {
            self.share_senders();
        }
        Ok(())
    }

    /// Tells every network's node who this computer sends as without offering: `send_as`'s names
    /// and the bots kept off the network.
    fn share_senders(&self) {
        let mut senders: Vec<String> = self.senders.locked().iter().cloned().collect();
        senders.extend(self.unoffered.locked().iter().cloned());
        for slot in self.slots() {
            slot.node.set_senders(senders.clone());
        }
    }

    /// An address name no bot or session was ever given, from `base`, kept for the session at `key` from now on
    /// ([`addresses`]): a bot never takes it, also after the session is renamed. Nor is it one of `ruled`, which the
    /// access rules name already.
    pub fn reserve(&self, store: &crate::store::Store, base: &str, key: &str, ruled: &[String]) -> Result<String> {
        // The lock `publish` holds while it gives the bots theirs.
        let _handles = self.handles.locked();
        let mut given = given_handles(store);
        let free = numbered(base, given.len() + ruled.len(), |h| {
            // Nor a bot's id, which a message names it by too.
            !given.contains_key(h) && !ruled.iter().any(|r| r == h) && !matches!(store.bot(h), Ok(Some(_)))
        });
        given.insert(free.clone(), addresses::session_holder(key));
        store.kv_set(KV_HANDLES, &json!(given).to_string()).context("couldn't save the address names")?;
        Ok(free)
    }

    /// Keeps the address name `name` for `owner` (a cloud assistant's `cloud:<clientId>`), as the account gave it:
    /// never numbered, and never taken from a bot or session that already has it (a bare `name` then names that one,
    /// and `name@cloud` still the assistant). True when `owner` holds it.
    pub fn claim(&self, store: &crate::store::Store, name: &str, owner: &str) -> Result<bool> {
        let _handles = self.handles.locked();
        let mut given = given_handles(store);
        if let Some(holder) = given.get(name) {
            return Ok(holder == owner);
        }
        if matches!(store.bot(name), Ok(Some(_))) {
            return Ok(false);
        }
        given.insert(name.to_owned(), owner.to_owned());
        store.kv_set(KV_HANDLES, &json!(given).to_string()).context("couldn't save the address names")?;
        Ok(true)
    }

    /// This computer's bot behind an address name, if any.
    pub fn bot_for(&self, handle: &str) -> Option<String> {
        self.handles.locked().bot(handle)
    }

    /// Gives `bots` their address names, for a test in no network.
    #[cfg(test)]
    pub fn name_for_test(&self, bots: &[crate::store::BotConfig]) {
        let names = bots.iter().map(|bot| (bot.id.clone(), bot.name.clone()));
        *self.handles.locked() = handles::Handles::of(names, &mut HashMap::default());
    }

    /// Takes in `node` as the network called `name`, for a test.
    #[cfg(test)]
    pub fn join_for_test(&self, name: &str, node: Node) {
        let slot = Slot { id: name.into(), name: name.into(), connector: Connector::Private, node: Arc::new(node) };
        self.slots.locked().push(slot);
    }
}

/// What follows the `@` of a cloud assistant's address. Never a computer's: one called `cloud` is `x@cloud.<network>`.
pub const CLOUD: &str = "cloud";

/// Whether a computer's name is `cloud`, which bare means the cloud assistants (`x@cloud`).
fn is_cloud(computer: &str) -> bool {
    computer.eq_ignore_ascii_case(CLOUD)
}

/// `computer.network`: a computer named with its network, while this computer is in several.
// interface-text-ok: an address
fn qualified(computer: &str, network: &str) -> String {
    format!("{computer}.{network}")
}

/// `desk.home` → (`desk`, `home`); a bare `desk` names no network.
pub fn split_computer(at: &str) -> (&str, Option<&str>) {
    at.split_once('.').map_or((at, None), |(computer, network)| (computer, Some(network)))
}

/// `name`, `name@computer` or `name@computer.network`, in parts.
fn split_address(name: &str) -> (&str, Option<(&str, Option<&str>)>) {
    name.rsplit_once('@').map_or((name, None), |(handle, at)| (handle, Some(split_computer(at))))
}

/// `a, b and c`.
fn list(names: &[impl AsRef<str>]) -> String {
    let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
    match &names[..] {
        [] => "none".into(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What a computer no rule matches gets: its bots' requests, and their answers, run under the `auto` ceiling
/// ([ceilings](../../../docs/features/codync-network.md#ceilings-auto-and-ask)).
pub const DEFAULT_ACCESS: codync_network::Access = codync_network::Access::Auto;

/// Before any bot runs: what goes on from the last host is held by the networks' rules as they are now, which name this
/// computer's bots by their address names. A network may take a while to come up ([`start`]).
pub fn prepare(hub: &Hub) {
    if let Err(error) = saved::migrate(&hub.store, &crate::service::data_dir()) {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep the network this computer was in");
    }
    if let Err(error) = crate::access::migrate::run(hub) {
        tracing::warn!(error = format!("{error:#}"), "couldn't make the access rules from the settings before them");
    }
    if !saved::load(&hub.store).is_empty() {
        drop(offered_bots(hub));
    }
}

/// Starts the node of every network this computer is in.
pub async fn start(hub: &Arc<Hub>) {
    api::follow_live(hub);
    for saved in saved::load(&hub.store) {
        let id = saved.id.clone();
        match boot(hub, &saved).await {
            Ok(slot) if !saved.auto_default => keep_members(hub, &slot).await,
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(network = id, error = format!("{error:#}"), "couldn't start a network");
                crate::analytics::network_failed(hub, crate::analytics::NetworkStage::Start);
            }
        }
    }
}

/// A network saved before the `auto` default keeps the computers already in it at `allow` (what they had), once.
async fn keep_members(hub: &Hub, slot: &Slot) {
    let _one = hub.network.changing.lock().await;
    let members: Vec<String> = slot.node.directory().into_iter().filter(|p| !p.me).map(|p| p.name).collect();
    let rules = saved::kept_members(slot.node.rules(), &members);
    // Saved first: whatever publishes meanwhile gives the node the saved ones.
    let kept = crate::access::set_network(&hub.store, &slot.id, &rules).and_then(|()| {
        slot.node.set_rules(rules)?;
        saved::update(&hub.store, &slot.id, |saved| saved.auto_default = true)
    });
    match kept {
        Ok(()) => {
            tracing::info!(network = slot.name, kept = members.len(), "computers already in the network keep allow");
        }
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't keep the network's computers at allow");
            crate::analytics::network_failed(hub, crate::analytics::NetworkStage::Migrate);
        }
    }
}

/// Starts one network's node and takes it in.
async fn boot(hub: &Arc<Hub>, saved: &saved::Saved) -> Result<Slot> {
    let (node, inbox) = start_node(hub, saved).await?;
    Ok(take_in(hub, saved, node, inbox))
}

async fn start_node(
    hub: &Hub,
    saved: &saved::Saved,
) -> Result<(Node, tokio::sync::mpsc::Receiver<codync_network::Message>)> {
    let (node, inbox) =
        Node::start(&saved::dir(&saved.id), &saved.connector).await.context("couldn't start the network")?;
    // Before its first hello, which tells the others.
    let own = crate::remote::managed::is_managed(&hub.store).then(|| CloudMember { id: node.id(), provider: None });
    node.set_clouds(saved.clouds.iter().cloned().chain(own).collect());
    Ok((node, inbox))
}

/// A started node becomes one of this computer's networks: its rules and name, what this computer
/// offers and sends as, and the letters that reach it.
fn take_in(
    hub: &Arc<Hub>,
    saved: &saved::Saved,
    node: Node,
    inbox: tokio::sync::mpsc::Receiver<codync_network::Message>,
) -> Slot {
    node.set_default_access(saved.default_now());
    if let Err(error) = node.set_rules(crate::access::network_rules(&hub.store, &saved.id)) {
        tracing::warn!(error = format!("{error:#}"), "couldn't apply the network's rules; none apply");
    }
    node.set_network_name(Some(saved.name.clone()));
    let (id, name, connector) = (saved.id.clone(), saved.name.clone(), saved.connector.clone());
    let slot = Slot { id, name, connector, node: Arc::new(node) };
    // Before anything finds the slot and keeps what its node knows.
    offers::restore(hub, &slot);
    let left = {
        // In one step: an answer given before goes with what is left, one given after finds its network.
        let mut slots = hub.network.slots.locked();
        slots.push(slot.clone());
        crate::chat::team::remote::left(hub, &slot)
    };
    tokio::spawn(watch(hub.clone(), slot.id.clone(), slot.node.changes()));
    tokio::spawn(count_dropped(hub.clone(), slot.node.woke()));
    publish(hub);
    tokio::spawn(crate::chat::team::remote::listen(hub.clone(), slot.id.clone(), left, inbox));
    calls::serve(hub, &slot);
    crate::remote::own_computers::changed(hub);
    tracing::info!(network = slot.name, computer = slot.node.name().as_deref().unwrap_or("(none yet)"), "network on");
    slot
}

/// Tells this computer's apps and paired phones what the networks look like now, after every
/// change a node reports. Ends when the node goes (leaving the network).
async fn watch(hub: Arc<Hub>, network: String, mut changes: tokio::sync::watch::Receiver<()>) {
    while changes.changed().await.is_ok() {
        // Its slot, looked up each time: holding it would keep the node, and this loop, alive after leaving.
        if let Ok(slot) = hub.network.slot(Some(&network)) {
            crate::remote_work::prune(&hub, &network, Some(&slot));
            crate::chat::group::across::prune(&hub);
        }
        // The saved networks have one writer at a time, which may just have left this one.
        let one = hub.network.changing.lock().await;
        if let Ok(slot) = hub.network.slot(Some(&network)) {
            cloud::keep(&hub, &slot);
            offers::keep(&hub, &slot);
        }
        drop(one);
        emit(&hub);
    }
}

/// Counts the times this computer dropped its connections to the others though they may still have worked
/// (`network_connections_dropped`): as it woke from a sleep shorter than their [`SILENCE`]. Ends when the node goes.
async fn count_dropped(hub: Arc<Hub>, mut wakes: tokio::sync::watch::Receiver<Option<Woke>>) {
    while wakes.changed().await.is_ok() {
        let Some(Woke { slept, connections: 1.., calls }) = *wakes.borrow_and_update() else { continue };
        if slept < SILENCE {
            let properties =
                Map::from_iter([("seconds".into(), slept.as_secs().into()), ("calls".into(), calls.into())]);
            crate::analytics::capture(&hub, crate::analytics::Event::NetworkConnectionsDropped, properties);
        }
    }
}

/// Offers this computer's visible bots to every network, under their address names, except those
/// kept off it, which only send, and gives each network's node its rules. Called after every change to a bot's name,
/// description, visibility or network switch, a session's address, or the rules.
pub fn publish(hub: &Hub) {
    // One at a time, from reading the bots and sessions to offering them: an older list can't
    // land after a newer one. ponytail: one lock for every hub in the process; per hub if tests mind.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.locked();
    let slots = hub.network.slots();
    if slots.is_empty() {
        return;
    }
    let bots = offered_bots(hub);
    hub.network.share_senders();
    let sessions: Vec<_> = hub.network.sessions.all(&hub.store).into_iter().filter(|s| !s.temporary).collect();
    for slot in slots {
        // A rule names an agent by the address it goes by now, which the bots just got: the rules change together with
        // what is offered, and nothing new is offered without them.
        let rules = crate::access::network_rules(&hub.store, &slot.id);
        if let Err(error) = slot.node.set_rules(rules.clone()) {
            tracing::warn!(network = slot.name, error = format!("{error:#}"), "couldn't apply a network's rules");
            continue;
        }
        let Some(bots) = &bots else { continue };
        // A session is offered only where a rule opens it by name ([`codync_network::rules::opens`]).
        let opened = sessions.iter().filter(|s| codync_network::rules::opens(&rules, &s.address)).map(|s| {
            let name = s.title.clone().unwrap_or_else(|| s.address.clone());
            let agent = Agent { id: s.address.clone(), name, about: String::new(), kind: s.kind };
            (agent, Reach::Mailbox { session: s.key.clone() })
        });
        slot.node.set_agents(bots.iter().cloned().chain(opened).collect::<Vec<_>>());
    }
}

/// The bots to offer, under the address names it gives them; `None` when they can't be read.
fn offered_bots(hub: &Hub) -> Option<Vec<(Agent, Reach)>> {
    let bots = crate::chat::team::visible_bots(&hub.store)
        .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "couldn't offer the bots to the network"))
        .ok()?;
    let mut handles = hub.network.handles.locked();
    let mut given = given_handles(&hub.store);
    let before = given.len();
    *handles = handles::Handles::of(bots.iter().map(|b| (b.id.clone(), b.name.clone())), &mut given);
    if given.len() != before
        && let Err(error) = hub.store.kv_set(KV_HANDLES, &json!(given).to_string())
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't save the bots' address names");
    }
    let (offered, kept_off): (Vec<_>, Vec<_>) = bots.iter().partition(|b| b.offered_to_network);
    *hub.network.unoffered.locked() = kept_off.iter().filter_map(|b| handles.handle(&b.id)).collect();
    let agent = |b: &crate::store::BotConfig| {
        let id = handles.handle(&b.id)?;
        Some((Agent { id, name: b.name.clone(), about: b.description.clone(), kind: AgentKind::Codync }, Reach::App))
    };
    Some(offered.into_iter().filter_map(agent).collect())
}

/// Every address name ever given out (name → bot id, or a session's key).
fn given_handles(store: &crate::store::Store) -> HashMap<String, String> {
    let mut given: HashMap<String, String> =
        store.kv_get(KV_HANDLES).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    // The cloud assistant's address name never goes to a bot (`chat::team::assistant::HANDLE`).
    given.entry(crate::chat::team::assistant::HANDLE.into()).or_insert_with(|| "assistant".into());
    given
}

/// This computer's host name, as a network name can hold it.
fn default_name() -> String {
    let host = gethostname::gethostname().to_string_lossy().into_owned();
    handle(host.split('.').next().unwrap_or("computer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_split_into_their_parts() {
        assert_eq!(split_address("reviewer"), ("reviewer", None));
        assert_eq!(split_address("reviewer@desk"), ("reviewer", Some(("desk", None))));
        assert_eq!(split_address("reviewer@desk.home"), ("reviewer", Some(("desk", Some("home")))));
        assert_eq!(split_computer(&qualified("desk", "home")), ("desk", Some("home")));
    }

    #[tokio::test]
    async fn connections_dropped_after_a_sleep_they_could_outlive_are_counted() {
        let hub = crate::chat::calls::context::tests::hub();
        let (wakes, woke) = tokio::sync::watch::channel(None);
        let counting = tokio::spawn(count_dropped(hub.clone(), woke));
        let nap = Duration::from_secs(6);
        for (slept, connections) in [(SILENCE, 2), (nap, 0), (nap, 2)] {
            wakes.send(Some(Woke { slept, connections, calls: 1 })).unwrap();
            tokio::task::yield_now().await;
        }
        drop(wakes);
        counting.await.unwrap();
        let sent = crate::analytics::tests::drained(&hub);
        let counted: Vec<_> = sent.iter().filter(|e| e["event"] == "network_connections_dropped").collect();
        assert_eq!(counted.len(), 1, "{sent:?}");
        assert_eq!((&counted[0]["properties"]["seconds"], &counted[0]["properties"]["calls"]), (&json!(6), &json!(1)));
    }

    /// A hub in the network `home`, with nothing offered there yet; its node, and the folder that keeps it.
    async fn hub_at_home() -> (Arc<Hub>, Arc<Node>, std::path::PathBuf) {
        let hub = crate::chat::calls::context::tests::hub();
        let folder = std::env::temp_dir().join(format!("codync-rules-{}", uuid::Uuid::new_v4()));
        let node = Node::start(&folder, &Connector::Private).await.unwrap().0;
        node.create("desk").unwrap();
        let (id, connector, node) = ("home".to_owned(), Connector::Private, Arc::new(node));
        saved::save(&hub.store, &[saved::Saved::new(id.clone(), id.clone(), connector.clone())]).unwrap();
        hub.network.slots.locked().push(Slot { name: id.clone(), id, connector, node: node.clone() });
        (hub, node, folder)
    }

    /// Bots take other names: what a rule says about one holds at the address it is offered under from then on, also a
    /// numbered one, which only offering them gives.
    #[tokio::test]
    async fn a_renamed_bot_is_offered_under_the_rules_it_had() {
        use codync_network::{Access, Rule};
        let (hub, node, folder) = hub_at_home().await;
        let named = |names: [&str; 2]| {
            for (id, name) in ["a", "b"].into_iter().zip(names) {
                hub.store.save_bot(&crate::chat::calls::context::tests::bot(id, name, "/nowhere")).unwrap();
            }
            publish(&hub);
            let mut offered: Vec<String> =
                node.directory().into_iter().filter(|p| p.me).flat_map(|p| p.agents).map(|a| a.id).collect();
            offered.sort();
            (offered, node.rules().into_iter().map(|rule| rule.to_agent).collect::<Vec<_>>())
        };
        let of = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(named(["Lead", "Reviewer"]), (of(&["lead", "reviewer"]), vec![]));
        let deny = |to| Rule::new(Access::Deny, "*@laptop", to).unwrap();
        crate::access::set_network(&hub.store, "home", &[deny("lead"), deny("reviewer")]).unwrap();
        assert_eq!(named(["Lead", "Coder"]), (of(&["coder", "lead"]), of(&["lead", "coder"])));
        let (offered, ruled) = named(["Writer", "Writer"]);
        assert_eq!(offered, ["writer", "writer-2"]);
        assert_eq!(ruled.iter().collect::<BTreeSet<_>>().len(), 2, "each its own: {ruled:?}");
        node.shutdown().await;
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A rule names a bot by its address, which the bot has also while no network offers it: before the first is up, and
    /// while it is hidden.
    #[tokio::test]
    async fn a_rule_that_names_a_bot_holds_it_also_while_no_network_offers_it() {
        use crate::chat::team::conversation::{Side, between, level};
        use crate::store::{BotConfig, PeerRule};
        use codync_network::{Access, Rule};
        let (hub, node, folder) = hub_at_home().await;
        let [al, bo] = [("a", "Al"), ("b", "Bo")].map(|(id, name)| {
            let cfg = crate::chat::calls::context::tests::bot(id, name, "/nowhere");
            hub.store.save_bot(&cfg).unwrap();
            cfg
        });
        let rules = [(Access::Ask, "bo"), (Access::Allow, "*")];
        let rules = rules.map(|(access, to)| Rule::new(access, "*@laptop", to).unwrap());
        crate::access::set_network(&hub.store, "home", &rules).unwrap();
        let rule =
            PeerRule::Computer { network: "home".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let rev = Side::Peer { id: "rev@laptop", name: "Rev on laptop", rule: &rule };
        let pages = [&al, &bo].map(|cfg| between(&hub, cfg, rev).unwrap());
        let held = || [level(&hub, &pages[0], "a"), level(&hub, &pages[1], "b")];
        assert_eq!(held(), [Access::Allow, Access::Ask], "nothing is offered yet");
        publish(&hub);
        assert_eq!(held(), [Access::Allow, Access::Ask], "offered");
        hub.store.save_bot(&BotConfig { hidden: true, ..bo }).unwrap();
        publish(&hub);
        assert_eq!(hub.network.handle_of("b"), None, "hidden");
        assert_eq!(held(), [Access::Allow, Access::Ask], "hidden");
        node.shutdown().await;
        let _ = std::fs::remove_dir_all(folder);
    }

    #[tokio::test]
    async fn a_computer_in_two_networks_finds_bots_by_short_addresses() {
        let root = std::env::temp_dir().join(format!("codync-recipient-{}", uuid::Uuid::new_v4()));
        let start = async |folder: &str| Node::start(&root.join(folder), &Connector::Private).await.unwrap().0;
        let offer = |node: &Node, id: &str| {
            let agent = Agent { id: id.into(), name: id.into(), about: String::new(), kind: AgentKind::Codync };
            node.set_agents([(agent, Reach::App)]);
        };
        // This computer is desk in home and in work; each has a computer called laptop.
        let (home, work) = (start("home").await, start("work").await);
        home.create("desk").unwrap();
        work.create("desk").unwrap();
        for (network, folder, agent) in [(&home, "laptop", "lead"), (&work, "other", "tester")] {
            let laptop = start(folder).await;
            offer(&laptop, agent);
            laptop.join(&network.invite().unwrap(), "laptop").await.unwrap();
            network.peers().await.unwrap();
        }
        let network = Network::default();
        let slot = |id: &str, node: Node| Slot {
            id: id.into(),
            name: id.into(),
            connector: Connector::Private,
            node: Arc::new(node),
        };
        network.slots.locked().extend([slot("home", home), slot("work", work)]);

        let there = |name: &str| match network.recipient(name).unwrap() {
            Recipient::There(t) => format!("{}.{}", t.address, t.network),
            Recipient::Here(bot) => format!("here: {bot}"),
        };
        let refused = network.recipient("lead@laptop").err().unwrap().to_string();
        assert!(refused.contains("lead@laptop.home and lead@laptop.work"), "{refused}");
        assert_eq!(there("lead@laptop.home"), "lead@laptop.home");
        assert_eq!(there("tester"), "tester@laptop.work", "only work offers it");
        assert_eq!(there("reviewer@desk.work"), "here: reviewer@desk.work", "desk is this computer");
        assert_eq!(there("nobody"), "here: nobody", "no network offers it");
        for slot in network.slots() {
            slot.node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
