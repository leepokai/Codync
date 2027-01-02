//! What the other computers in a network offered when they last said, kept so that this host lists the bots of one that is
//! away also after a restart of its own ([groups across computers](../../../docs/features/groups-across-computers.md)).
//! Each network has a row of its own in the store and not a field in the saved networks: an offer that can't be read
//! never costs those. Only what the user's own computers offer is kept, so it goes as one leaves the network or the
//! account.

use super::{Slot, saved};
use crate::LockExt;
use crate::analytics::{self, NetworkStage};
use crate::hub::Hub;
use crate::remote::{own_computers, owner};
use anyhow::Result;
use codync_network::{Peer, PeerOffer};
use std::collections::HashSet;
use std::sync::atomic::Ordering;

/// kv: what the members of the network with this id offer.
fn row(network: &str) -> String {
    format!("network_offers.{network}")
}

fn kept(hub: &Hub, network: &str) -> Vec<PeerOffer> {
    hub.store.kv_get_json(&row(network)).unwrap_or_default()
}

/// Keeps those of `offers` that the user's own computers made. In no account none is the user's own, and each member
/// of the network counts.
fn save(hub: &Hub, network: &str, mut offers: Vec<PeerOffer>) {
    if owner::owner(&hub.store).is_some() {
        offers.retain(|offer| own_computers::is_listed(hub, &offer.id.to_string()));
    }
    if kept(hub, network) == offers {
        return;
    }
    if let Err(error) = hub.store.kv_set_json(&row(network), &offers) {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep what the other computers offer");
        analytics::network_failed(hub, NetworkStage::KeepOffers);
    }
}

/// Gives the node of `slot`, which just started, what was kept.
pub fn restore(hub: &Hub, slot: &Slot) {
    slot.node.set_peer_offers(kept(hub, &slot.id));
}

/// Keeps what `slot`'s node knows, for the next start.
pub fn keep(hub: &Hub, slot: &Slot) {
    let _one = hub.network.keeping_offers.locked();
    save(hub, &slot.id, slot.node.peer_offers());
}

/// Other computers are the user's own now: what is kept follows, also in a network that isn't up. A member that left the
/// account stays listed with its bots until the next start, as any other member is.
pub fn own_changed(hub: &Hub) {
    let _one = hub.network.keeping_offers.locked();
    let slots = hub.network.slots();
    for network in saved::load(&hub.store) {
        let node = slots.iter().find(|slot| slot.id == network.id).map(|slot| &slot.node);
        save(hub, &network.id, node.map_or_else(|| kept(hub, &network.id), |node| node.peer_offers()));
    }
}

/// This computer left `network`.
pub fn drop_network(hub: &Hub, network: &str) -> Result<()> {
    let _one = hub.network.keeping_offers.locked();
    hub.store.kv_delete(&row(network))
}

/// Counts, once in a run of this host, that the user was shown none of the bots of a computer of theirs among `listed`,
/// as it is away and nothing is known of it: what keeping the offers prevents.
pub fn count_unknown(hub: &Hub, listed: &[Peer]) {
    let known: HashSet<_> =
        hub.network.slots().iter().flat_map(|slot| slot.node.peer_offers()).map(|offer| offer.id).collect();
    let unknown =
        |peer: &&Peer| !peer.online && !known.contains(&peer.id) && own_computers::is_own(hub, &peer.id.to_string());
    let computers = listed.iter().filter(unknown).count();
    if computers > 0 && !hub.network.counted_unknown.swap(true, Ordering::Relaxed) {
        analytics::network_bots_unknown(hub, computers);
    }
}

#[cfg(test)]
mod tests {
    use super::super::take_in;
    use super::*;
    use crate::chat::calls::context::tests::hub;
    use codync_network::{Agent, AgentKind, Connector, Node, Reach};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    /// A host in the network `home` with the laptop, which offers Lead and is in the same account.
    struct Home {
        hub: Arc<Hub>,
        laptop: Node,
        root: PathBuf,
    }

    impl Home {
        async fn new() -> Self {
            let root = std::env::temp_dir().join(format!("codync-offers-{}", uuid::Uuid::new_v4()));
            let laptop = Node::start(&root.join("laptop"), &Connector::Private).await.unwrap().0;
            let home = Self { hub: hub(), laptop, root };
            let network = saved::Saved::new("home".into(), "home".into(), Connector::Private);
            saved::save(&home.hub.store, &[network]).unwrap();
            home.own(true);
            home.start().await;
            let lead = Agent { id: "lead".into(), name: "Lead".into(), about: String::new(), kind: AgentKind::Codync };
            home.laptop.set_agents([(lead, Reach::App)]);
            home.laptop.join(&home.slot().node.invite().unwrap(), "laptop").await.unwrap();
            home.until(|| !home.kept().is_empty()).await;
            home
        }

        /// The host started again after the laptop went off.
        async fn restarted() -> Self {
            let home = Self::new().await;
            home.laptop.shutdown().await;
            home.stop().await;
            home.start().await;
            home
        }

        /// Whether the laptop is in the account, which has another computer too.
        fn own(&self, laptop: bool) {
            let laptop = laptop.then(|| self.laptop.id().to_string());
            let keys: Vec<&str> = laptop.as_deref().into_iter().chain(["another"]).collect();
            own_computers::have_for_test(&self.hub, &keys);
        }

        /// As `network::start` has it, in a folder of the test's.
        async fn start(&self) {
            let network = saved::load(&self.hub.store).remove(0);
            let (node, inbox) = Node::start(&self.root.join("desk"), &network.connector).await.unwrap();
            if node.name().is_none() {
                node.create("desk").unwrap();
            }
            take_in(&self.hub, &network, node, inbox);
        }

        async fn stop(&self) {
            // Not in the loop's head, which would hold the lock all through it: `watch` needs it meanwhile.
            let slots = std::mem::take(&mut *self.hub.network.slots.locked());
            for slot in slots {
                slot.node.shutdown().await;
            }
        }

        fn slot(&self) -> Slot {
            self.hub.network.slots().remove(0)
        }

        fn kept(&self) -> Vec<String> {
            names(kept(&self.hub, "home").into_iter().flat_map(|offer| offer.agents))
        }

        /// What the laptop is listed with, which is away.
        fn listed(&self) -> Vec<String> {
            let laptop =
                self.slot().node.directory().into_iter().find(|peer| !peer.me).expect("the laptop is a member");
            assert!(!laptop.online);
            names(laptop.agents)
        }

        async fn until(&self, done: impl Fn() -> bool) {
            for _ in 0..200 {
                if done() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            panic!("not within 10 s: {:?}", self.kept());
        }

        async fn ends(self) {
            self.laptop.shutdown().await;
            self.stop().await;
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn names(agents: impl IntoIterator<Item = Agent>) -> Vec<String> {
        agents.into_iter().map(|agent| agent.name).collect()
    }

    const NONE: [&str; 0] = [];

    #[tokio::test]
    async fn a_computer_that_left_the_account_is_not_kept_again_while_it_is_in_the_network() {
        let home = Home::new().await;
        home.own(false);
        assert_eq!(home.kept(), NONE);
        // As it does after every change of the node, which still hears from the laptop.
        keep(&home.hub, &home.slot());
        assert_eq!(home.kept(), NONE);
        home.own(true);
        assert_eq!(home.kept(), ["Lead"], "it is back in the account");
        owner::remember(&home.hub, None).unwrap();
        keep(&home.hub, &home.slot());
        assert_eq!(home.kept(), ["Lead"], "in no account each member counts");
        home.ends().await;
    }

    #[tokio::test]
    async fn a_computer_that_leaves_the_account_while_it_is_away_is_forgotten_at_the_next_start() {
        let home = Home::restarted().await;
        home.own(false);
        assert_eq!(home.kept(), NONE);
        assert_eq!(home.listed(), ["Lead"], "a refusal can still say that it isn't in the account");
        home.stop().await;
        home.start().await;
        assert_eq!(home.listed(), NONE);
        home.ends().await;
    }

    #[tokio::test]
    async fn a_network_that_is_not_up_keeps_what_the_users_own_computers_offer() {
        let home = Home::restarted().await;
        home.stop().await;
        own_computers::have_for_test(&home.hub, &[&home.laptop.id().to_string()]);
        assert_eq!(home.kept(), ["Lead"], "another computer left the account");
        home.own(false);
        assert_eq!(home.kept(), NONE);
        home.ends().await;
    }

    #[tokio::test]
    async fn a_computer_that_leaves_the_network_is_forgotten() {
        let home = Home::restarted().await;
        assert_eq!(home.kept(), ["Lead"]);
        home.slot().node.remove("laptop", false).unwrap();
        home.until(|| home.kept().is_empty()).await;
        home.ends().await;
    }

    #[tokio::test]
    async fn a_computer_nothing_is_known_of_is_counted_once_a_run() {
        let home = Home::restarted().await;
        let list = || count_unknown(&home.hub, &home.slot().node.directory());
        list();
        home.slot().node.set_peer_offers(vec![]);
        list();
        list();
        let sent = analytics::tests::drained(&home.hub);
        let counted: Vec<_> = sent.iter().filter(|event| event["event"] == "network_bots_unknown").collect();
        assert_eq!(counted.len(), 1, "{sent:?}");
        assert_eq!(counted[0]["properties"]["computers"], 1);
        home.ends().await;
    }
}
