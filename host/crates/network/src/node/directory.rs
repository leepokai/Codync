//! Who offers what: the last word from every other computer, and finding an agent by name.

use super::{Inner, locked};
use crate::roster::Role;
use crate::types::{Address, Peer, PeerOffer};
use crate::wire::{Agent, CloudMember, Edition, Offer};
use anyhow::{Result, anyhow, bail};
use iroh::EndpointId;
use std::collections::HashMap;

/// What a computer offered when it last said, and whether the last try got through.
#[derive(Default)]
pub(super) struct Seen {
    /// None while nothing is known of it: it never said, nor does the app know from before.
    agents: Option<Vec<Agent>>,
    /// Which of its offers `agents` is, when it said.
    edition: Option<Edition>,
    /// It made an offer since this node started, if only of no agents.
    offered: bool,
    answered: bool,
}

impl Seen {
    /// Whether what is kept comes after `offer`, of the same start of that computer.
    fn newer_than(&self, offer: &Offer) -> bool {
        self.edition.as_ref().zip(offer.edition.as_ref()).is_some_and(|(k, o)| k.run == o.run && k.count > o.count)
    }
}

/// The computer name an address uses for this one before it is in a network.
const LOCAL: &str = "local";
/// What another computer's offer may hold before the rest is left out: these show in every app
/// and in agents' prompts.
const MAX_AGENTS: usize = 200;
const MAX_AGENT_NAME: usize = 80;
const MAX_ABOUT: usize = 1024;

/// Whether `name` can be a provider's: a short name, as a warning puts it in a sentence.
fn is_provider_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_alphanumeric() || " .-&".contains(c))
}

/// Another computer's agents within bounds: the first [`MAX_AGENTS`] with an id a letter can
/// carry ([`wire::MAX_ADDRESS`](crate::wire::MAX_ADDRESS)), their names and descriptions cut to length.
fn bounded(agents: Vec<Agent>) -> Vec<Agent> {
    let cut = |text: &mut String, max: usize| {
        if text.len() > max {
            let end = (0..=max).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
            text.truncate(end);
        }
    };
    agents
        .into_iter()
        .filter(|a| !a.id.is_empty() && a.id.len() <= crate::wire::MAX_ADDRESS)
        .take(MAX_AGENTS)
        .map(|mut a| {
            cut(&mut a.name, MAX_AGENT_NAME);
            cut(&mut a.about, MAX_ABOUT);
            a
        })
        .collect()
}

impl Inner {
    /// Notes that `id` answered with `offer`, or (`None`) that it didn't. An offer older than the one kept (two hellos
    /// at once can arrive the other way round) says only that it answers.
    pub(super) fn saw(&self, id: EndpointId, offer: Option<Offer>) {
        let learned = offer.as_ref().is_some_and(|o| self.heard_clouds(id, &o.clouds));
        let mut seen = locked(&self.seen);
        let heard = seen.entry(id).or_default();
        let answered = offer.is_some();
        let turned = std::mem::replace(&mut heard.answered, answered) != answered;
        let mut changed = learned || turned;
        if let Some(offer) = offer.filter(|o| !heard.newer_than(o)) {
            let agents = Some(bounded(offer.agents));
            changed |= heard.agents != agents;
            heard.agents = agents;
            heard.edition = offer.edition;
            heard.offered = true;
        }
        drop(seen);
        if changed {
            self.changed.send_replace(());
        }
    }

    /// The members that don't answer offered what `offers` says, or nothing known.
    pub(super) fn set_peer_offers(&self, offers: Vec<PeerOffer>) {
        let mut offers: HashMap<_, _> = offers.into_iter().map(|offer| (offer.id, bounded(offer.agents))).collect();
        let others = self.others();
        let mut seen = locked(&self.seen);
        let mut changed = false;
        for id in others {
            let heard = seen.entry(id).or_default();
            if !heard.answered {
                let agents = offers.remove(&id);
                changed |= heard.agents != agents;
                heard.agents = agents;
            }
        }
        drop(seen);
        if changed {
            self.changed.send_replace(());
        }
    }

    /// What each other member offered, where that is known.
    pub(super) fn peer_offers(&self) -> Vec<PeerOffer> {
        let others = self.others();
        let seen = locked(&self.seen);
        let offer = |id| Some(PeerOffer { id, agents: seen.get(&id)?.agents.clone()? });
        others.into_iter().filter_map(offer).collect()
    }

    /// Notes whether a call got through to `id`, which says nothing of what it offers.
    pub(super) fn reached(&self, id: EndpointId, answered: bool) {
        let before = std::mem::replace(&mut locked(&self.seen).entry(id).or_default().answered, answered);
        if before != answered {
            self.changed.send_replace(());
        }
    }

    /// Takes in which members `from` says are cloud computers; true when that taught this one something. Being one is
    /// only ever added: it makes a member trusted less, so a wrong word costs a warning, never hides one. A cloud
    /// computer is heard about itself alone, and never on who runs it.
    fn heard_clouds(&self, from: EndpointId, said: &[CloudMember]) -> bool {
        let Some(roster) = locked(&self.roster).clone() else { return false };
        let mut clouds = locked(&self.clouds);
        let itself = clouds.contains_key(&from) || said.iter().any(|c| c.id == from);
        let mut learned = false;
        for c in said.iter().filter(|c| roster.is_member(&c.id) && (!itself || c.id == from) && c.id != self.me()) {
            let provider = c.provider.clone().filter(|p| !itself && is_provider_name(p));
            let known = clouds.entry(c.id).or_insert_with(|| {
                learned = true;
                CloudMember { id: c.id, provider: None }
            });
            if known.provider.is_none() && provider.is_some() {
                known.provider = provider;
                learned = true;
            }
        }
        learned
    }

    /// Notes that `id` just joined, so it answers: what it offers comes with its first hello.
    pub(super) fn joined(&self, id: EndpointId) {
        locked(&self.seen).insert(id, Seen { answered: true, ..Seen::default() });
        self.changed.send_replace(());
    }

    /// Whether `id` can read a letter that carries a level, as far as it said: a computer from before levels travelled
    /// makes its offers without an edition. One that hasn't made any yet is taken to.
    pub(super) fn reads_levels(&self, id: &EndpointId) -> bool {
        locked(&self.seen).get(id).is_none_or(|heard| !heard.offered || heard.edition.is_some())
    }

    /// This computer, then every other member as last heard, by name.
    pub(super) fn directory(&self) -> Vec<Peer> {
        let me = self.me();
        let roster = locked(&self.roster).clone();
        let mine = Peer {
            id: me,
            name: roster.as_ref().map_or_else(|| LOCAL.into(), |r| r.name(&me)),
            role: roster.as_ref().and_then(|r| r.role(&me)).unwrap_or(Role::Owner),
            me: true,
            online: true,
            agents: self.offered(),
            cloud: locked(&self.clouds).get(&me).cloned(),
        };
        let clouds = locked(&self.clouds).clone();
        let seen = locked(&self.seen);
        let mut others: Vec<Peer> = roster
            .iter()
            .flat_map(|r| r.members().iter())
            .filter(|(id, _)| **id != me)
            .map(|(id, m)| {
                let heard = seen.get(id);
                Peer {
                    id: *id,
                    name: m.name.clone(),
                    role: m.role,
                    me: false,
                    online: heard.is_some_and(|s| s.answered),
                    agents: heard.and_then(|s| s.agents.clone()).unwrap_or_default(),
                    cloud: clouds.get(id).cloned(),
                }
            })
            .collect();
        others.sort_by(|a, b| a.name.cmp(&b.name));
        std::iter::once(mine).chain(others).collect()
    }

    pub(super) fn resolve(&self, name: &str) -> Result<Address> {
        let name = name.trim();
        let peers = self.directory();
        if name.contains('@') {
            let address: Address = name.parse()?;
            let peer = peers
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(&address.computer))
                .ok_or_else(|| anyhow!("no computer called {}", address.computer))?;
            return Ok(Address { agent: address.agent, computer: peer.name.clone() });
        }
        // Nearest first: this computer's own agents win.
        let found: Vec<Address> = peers
            .iter()
            .filter(|p| p.agents.iter().any(|a| a.id == name))
            .map(|p| Address { agent: name.into(), computer: p.name.clone() })
            .collect();
        match &found[..] {
            [] => bail!("no agent called {name}; list the agents to see who is around"),
            [only] => Ok(only.clone()),
            [first, ..] if peers[0].agents.iter().any(|a| a.id == name) => Ok(first.clone()),
            many => {
                let names: Vec<String> = many.iter().map(ToString::to_string).collect();
                bail!("more than one agent is called {name}: {}; use the full address", names.join(", "))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::super::testing::agent;
    use super::*;
    use crate::types::Connector;
    use crate::wire::AgentKind;

    #[test]
    fn another_computers_offer_is_cut_to_bounds() {
        let agent = |id: String, name: String, about: String| Agent { id, name, about, kind: AgentKind::Codync };
        let mut offer = vec![agent("x".repeat(257), "an id no letter carries".into(), String::new())];
        // Forty characters of any script is an address name a letter carries.
        offer.push(agent("審".repeat(40), "審計".into(), String::new()));
        offer.extend((0..300).map(|n| agent(format!("bot-{n}"), "é".repeat(100), "a".repeat(5000))));
        let kept = bounded(offer);
        assert_eq!(kept.len(), MAX_AGENTS);
        assert_eq!(kept[0].id, "審".repeat(40));
        assert_eq!(kept[1].id, "bot-0");
        assert!(kept[1].name.len() <= MAX_AGENT_NAME && kept[1].name.chars().all(|c| c == 'é'));
        assert_eq!(kept[1].about.len(), MAX_ABOUT);
    }

    #[tokio::test]
    async fn an_older_offer_that_arrives_late_does_not_undo_a_newer_one() {
        let dir = std::env::temp_dir().join(format!("codync-network-offers-{}", crate::wire::random_hex(8)));
        let (node, _inbox) = Node::start(&dir, &Connector::Private).await.expect("start an isolated node");
        let desk = iroh::SecretKey::generate().public();
        let offer = |run: &str, count: u64, ids: &[&str]| {
            let agents = ids.iter().map(|id| agent(id).0).collect();
            Some(Offer { agents, edition: Some(Edition { run: run.into(), count }), clouds: vec![] })
        };
        let kept = || -> Vec<String> {
            locked(&node.inner.seen)[&desk].agents.iter().flatten().map(|a| a.id.clone()).collect()
        };
        node.inner.saw(desk, offer("a", 4, &["reviewer"]));
        node.inner.saw(desk, None);
        node.inner.saw(desk, offer("a", 3, &[]));
        assert_eq!(kept(), ["reviewer"], "the late answer is the older one");
        assert!(locked(&node.inner.seen)[&desk].answered, "it still says the computer answers");
        node.inner.saw(desk, offer("a", 5, &[]));
        assert!(kept().is_empty(), "a newer offer of none");
        node.inner.saw(desk, offer("b", 0, &["coder"]));
        assert_eq!(kept(), ["coder"], "a restarted computer counts from the beginning");
        node.inner.saw(desk, Some(Offer { agents: vec![agent("lead").0], edition: None, clouds: vec![] }));
        assert_eq!(kept(), ["lead"], "an older version doesn't count");
        node.shutdown().await;
        std::fs::remove_dir_all(dir).expect("remove isolated state");
    }

    #[tokio::test]
    async fn a_computer_that_is_away_is_listed_with_what_it_offered_before() {
        let root = std::env::temp_dir().join(format!("codync-network-kept-{}", crate::wire::random_hex(8)));
        let start =
            async |name: &str| Node::start(&root.join(name), &Connector::Private).await.expect("start a node").0;
        let (desk, laptop) = (start("desk").await, start("laptop").await);
        desk.create("desk").expect("a network");
        laptop.set_agents([agent("lead")]);
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        assert!(desk.peer_offers().is_empty(), "it hasn't said yet");
        desk.peers().await.expect("asked");
        let (id, kept) = (laptop.id(), desk.peer_offers());
        for node in [laptop, desk] {
            node.shutdown().await;
        }

        let desk = start("desk").await;
        let listed = || {
            let laptop = desk.directory().into_iter().find(|p| p.id == id).expect("a member");
            (laptop.online, laptop.agents.into_iter().map(|a| a.id).collect::<Vec<_>>())
        };
        assert_eq!(listed(), (false, vec![]), "nobody told it");
        let stranger = PeerOffer { id: iroh::SecretKey::generate().public(), agents: vec![agent("spy").0] };
        let changes = desk.changes();
        desk.set_peer_offers(kept.iter().cloned().chain([stranger]).collect());
        assert!(changes.has_changed().expect("it runs"));
        assert_eq!(listed(), (false, vec!["lead".to_owned()]));
        assert_eq!(desk.peer_offers(), kept, "only of members");
        assert!(desk.reads_levels("laptop"), "it is no older version for having said nothing since");

        desk.inner.saw(id, Some(Offer { agents: vec![], edition: None, clouds: vec![] }));
        desk.set_peer_offers(kept);
        assert_eq!(listed(), (true, vec![]), "what it says itself goes first");
        desk.inner.saw(id, None);
        assert_eq!(desk.peer_offers(), [PeerOffer { id, agents: vec![] }], "known to offer none");
        desk.set_peer_offers(vec![]);
        assert!(desk.peer_offers().is_empty(), "forgotten");
        desk.shutdown().await;
        std::fs::remove_dir_all(root).expect("remove isolated state");
    }

    #[tokio::test]
    async fn a_computer_back_with_word_of_a_cloud_computer_is_online_at_once() {
        let root = std::env::temp_dir().join(format!("codync-network-back-{}", crate::wire::random_hex(8)));
        let start =
            async |name: &str| Node::start(&root.join(name), &Connector::Private).await.expect("start a node").0;
        let (desk, laptop) = (start("desk").await, start("laptop").await);
        desk.create("desk").expect("a network");
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        let id = laptop.id();
        desk.inner.saw(id, None);
        let clouds = vec![CloudMember { id, provider: None }];
        desk.inner.saw(id, Some(Offer { agents: vec![], edition: None, clouds }));
        let peer = desk.inner.directory().into_iter().find(|p| p.id == id).expect("a member");
        assert!(peer.cloud.is_some(), "what it said is taken in");
        assert!(peer.online, "it answered");
        for node in [desk, laptop] {
            node.shutdown().await;
        }
        std::fs::remove_dir_all(root).expect("remove isolated state");
    }

    #[tokio::test]
    async fn a_computer_shows_by_what_it_offers_whether_it_reads_a_level() {
        let root = std::env::temp_dir().join(format!("codync-network-levels-{}", crate::wire::random_hex(8)));
        let start =
            async |name: &str| Node::start(&root.join(name), &Connector::Private).await.expect("start a node").0;
        let (desk, laptop) = (start("desk").await, start("laptop").await);
        desk.create("desk").expect("a network");
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        assert!(desk.reads_levels("laptop"), "it hasn't said what it offers");
        laptop.go_as_older();
        for agents in [vec![], vec![agent("lead")]] {
            laptop.set_agents(agents);
            desk.peers().await.expect("asked");
            assert!(!desk.reads_levels("laptop"), "one from before levels travelled, whatever it offers");
        }
        assert!(laptop.reads_levels("desk") && desk.reads_levels("elsewhere"), "never heard of");
        for node in [desk, laptop] {
            node.shutdown().await;
        }
        std::fs::remove_dir_all(root).expect("remove isolated state");
    }

    /// Versions before editions send and read hellos without one.
    #[test]
    fn an_offer_reads_with_and_without_its_edition() {
        let old: Offer = serde_json::from_value(serde_json::json!({"agents": []})).expect("an older hello");
        assert!(old.edition.is_none());
        assert_eq!(serde_json::to_value(old).expect("JSON"), serde_json::json!({"agents": []}));
    }
}
