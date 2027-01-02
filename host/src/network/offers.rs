//! What the other computers in a network offered when they last said, kept so that this host lists the bots of one that is
//! away also after a restart of its own ([groups across computers](../../../docs/features/groups-across-computers.md)).
//! Each network has a row of its own in the store and not a field in the saved networks: an offer that can't be read
//! never costs those. What is kept of a computer goes as it leaves the network or the user's account.

use super::{Slot, saved};
use crate::LockExt;
use crate::analytics::{self, NetworkStage};
use crate::hub::Hub;
use crate::remote::own_computers;
use anyhow::Result;
use codync_network::PeerOffer;
use std::sync::atomic::Ordering;

/// kv: what the members of the network with this id offer.
fn row(network: &str) -> String {
    format!("network_offers.{network}")
}

fn kept(hub: &Hub, network: &str) -> Vec<PeerOffer> {
    hub.store.kv_get_json(&row(network)).unwrap_or_default()
}

fn save(hub: &Hub, network: &str, offers: &[PeerOffer]) {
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
    let _one = hub.network.keeping_offers.locked();
    slot.node.set_peer_offers(kept(hub, &slot.id));
}

/// Keeps what `slot`'s node knows, for the next start; a computer that left the network goes.
pub fn keep(hub: &Hub, slot: &Slot) {
    let _one = hub.network.keeping_offers.locked();
    save(hub, &slot.id, &slot.node.peer_offers());
}

/// The computers with `keys` left the user's account: nothing is kept of them, in any network. One that answers is a
/// member of the network all the same, listed with what it offers.
pub fn forget(hub: &Hub, keys: &[String]) {
    let _one = hub.network.keeping_offers.locked();
    let slots = hub.network.slots();
    for network in saved::load(&hub.store) {
        let node = slots.iter().find(|slot| slot.id == network.id).map(|slot| &slot.node);
        let mut offers = node.map_or_else(|| kept(hub, &network.id), |node| node.peer_offers());
        offers.retain(|offer| !keys.contains(&offer.id.to_string()));
        save(hub, &network.id, &offers);
        if let Some(node) = node {
            node.set_peer_offers(offers);
        }
    }
}

/// This computer left `network`.
pub fn drop_network(hub: &Hub, network: &str) -> Result<()> {
    let _one = hub.network.keeping_offers.locked();
    hub.store.kv_delete(&row(network))
}

/// Counts, once in a run of this host, that the user was shown none of the bots of a computer of theirs, as it is away
/// and nothing is known of it: what keeping the offers prevents.
pub fn count_unknown(hub: &Hub) {
    let unknown = |slot: &Slot| {
        let known = slot.node.peer_offers();
        let away = slot.node.directory().into_iter().filter(|peer| !peer.me && !peer.online);
        away.filter(|peer| known.iter().all(|offer| offer.id != peer.id))
            .filter(|peer| own_computers::is_own(hub, &peer.id.to_string()))
            .count()
    };
    let computers: usize = hub.network.slots().iter().map(unknown).sum();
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

    /// A host in the network `home` with the laptop, which offers Lead, is in the same account and is off.
    struct Home {
        hub: Arc<Hub>,
        /// The laptop's key.
        laptop: String,
        root: PathBuf,
    }

    impl Home {
        /// The host started again after the laptop went off.
        async fn restarted() -> Self {
            let root = std::env::temp_dir().join(format!("codync-offers-{}", uuid::Uuid::new_v4()));
            let laptop = Node::start(&root.join("laptop"), &Connector::Private).await.unwrap().0;
            let home = Self { hub: hub(), laptop: laptop.id().to_string(), root };
            let network = saved::Saved::new("home".into(), "home".into(), Connector::Private);
            saved::save(&home.hub.store, &[network]).unwrap();
            own_computers::have_for_test(&home.hub, &[&home.laptop]);
            home.start().await;
            let lead = Agent { id: "lead".into(), name: "Lead".into(), about: String::new(), kind: AgentKind::Codync };
            laptop.set_agents([(lead, Reach::App)]);
            laptop.join(&home.node().invite().unwrap(), "laptop").await.unwrap();
            home.until(|| !home.kept().is_empty()).await;
            laptop.shutdown().await;
            home.stop().await;
            home.start().await;
            home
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

        fn node(&self) -> Arc<Node> {
            self.hub.network.slots()[0].node.clone()
        }

        fn kept(&self) -> Vec<PeerOffer> {
            kept(&self.hub, "home")
        }

        /// What the laptop is listed with.
        fn listed(&self) -> Vec<String> {
            let laptop = self.node().directory().into_iter().find(|peer| !peer.me).expect("the laptop is a member");
            assert!(!laptop.online);
            laptop.agents.into_iter().map(|agent| agent.name).collect()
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
            self.stop().await;
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[tokio::test]
    async fn a_computer_that_leaves_the_account_is_forgotten_also_where_its_network_is_not_up() {
        let home = Home::restarted().await;
        assert_eq!(home.listed(), ["Lead"]);
        own_computers::have_for_test(&home.hub, &[]);
        assert_eq!((home.listed(), home.kept()), (vec![], vec![]));
        home.ends().await;

        let home = Home::restarted().await;
        home.stop().await;
        own_computers::have_for_test(&home.hub, &[]);
        assert_eq!(home.kept(), []);
        home.ends().await;
    }

    #[tokio::test]
    async fn a_computer_that_leaves_the_network_is_forgotten() {
        let home = Home::restarted().await;
        assert_eq!(home.kept().len(), 1);
        home.node().remove("laptop", false).unwrap();
        home.until(|| home.kept().is_empty()).await;
        home.ends().await;
    }

    #[tokio::test]
    async fn a_computer_nothing_is_known_of_is_counted_once_a_run() {
        let home = Home::restarted().await;
        count_unknown(&home.hub);
        home.node().set_peer_offers(vec![]);
        count_unknown(&home.hub);
        count_unknown(&home.hub);
        let sent = analytics::tests::drained(&home.hub);
        let counted: Vec<_> = sent.iter().filter(|event| event["event"] == "network_bots_unknown").collect();
        assert_eq!(counted.len(), 1, "{sent:?}");
        assert_eq!(counted[0]["properties"]["computers"], 1);
        home.ends().await;
    }
}
