//! Which computers of this one's networks are the user's own: those in its Codync account
//! (docs/features/groups-across-computers.md#which-computers-are-the-users-own). A network may hold somebody
//! else's computer too, so what only the user's own may do asks here, by the key the other computer's connection proved
//! and never by a name. This computer tells the cloud its keys and keeps the account's others as last pulled, which hold
//! with the cloud unreachable and go with the account.

use super::{cloud, owner};
use crate::analytics::{self, NetworkStage};
use crate::hub::Hub;
use crate::network::saved;
use anyhow::Result;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;

/// kv: the keys of the account's other computers, as last pulled.
const KV: &str = "account_network_keys";

/// `networkKeys` in the cloud's state.
#[derive(Deserialize)]
pub struct Listed {
    /// This computer's, as the cloud has them.
    mine: BTreeSet<String>,
    /// Those of the account's other computers.
    account: Vec<String>,
}

/// Whether the computer with key `id` in one of this one's networks is in the same account. Never while this computer is
/// in none.
pub fn is_own(hub: &Hub, id: &str) -> bool {
    owner::owner(&hub.store).is_some() && is_listed(hub, id)
}

/// Whether the account's list has the key `id`, also while the cloud is off, when none is [`is_own`].
pub fn is_listed(hub: &Hub, id: &str) -> bool {
    kept(hub).iter().any(|own| own == id)
}

/// Whether the computer with key `id` is the user's, but not [`is_own`] while the cloud is switched off here.
pub fn is_switched_off(hub: &Hub, id: &str) -> bool {
    is_listed(hub, id) && !is_own(hub, id)
}

fn kept(hub: &Hub) -> Vec<String> {
    hub.store.kv_get_json(KV).unwrap_or_default()
}

/// Keeps the keys the cloud just listed, and sends it this computer's where it has others. Keys it doesn't take leave
/// the rest of the pull as it is: the next one sends them again.
pub async fn take(hub: &Hub, base: &str, listed: Listed) -> Result<()> {
    keep(hub, &listed.account)?;
    if let Some(mine) = mine(hub).filter(|mine| *mine != listed.mine) {
        send(hub, base, &mine).await;
    }
    Ok(())
}

/// The account's other computers are those with `keys`.
fn keep(hub: &Hub, keys: &[String]) -> Result<()> {
    let before = kept(hub);
    if before != keys {
        hub.store.kv_set_json(KV, &keys)?;
        // What only the user's own computers may have here goes with the key, and what is kept of them.
        crate::chat::group::across::prune(hub);
        let left: Vec<String> = before.into_iter().filter(|key| !keys.contains(key)).collect();
        crate::network::offers::forget(hub, &left);
        crate::network::emit(hub);
    }
    Ok(())
}

/// The account's list goes with it (`owner::remember`).
pub fn forget(hub: &Hub) -> Result<()> {
    keep(hub, &[])
}

/// Puts this computer in an account whose other computers have `keys`.
#[cfg(test)]
pub fn have_for_test(hub: &Hub, keys: &[&str]) {
    // Nothing listens there; with the cloud off a computer is in no account.
    hub.store.kv_set("test_cloud_url", "http://127.0.0.1:9").expect("saved");
    let user = cloud::Owner { user_id: "user_1".into(), email: None };
    owner::remember(hub, Some(&user)).expect("signed in");
    keep(hub, &keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>()).expect("kept");
}

/// This computer's keys, once each of its networks is up: while one still starts, or can't, the cloud keeps what it has.
fn mine(hub: &Hub) -> Option<BTreeSet<String>> {
    let slots = hub.network.slots();
    (slots.len() == saved::load(&hub.store).len()).then(|| slots.iter().map(|s| s.node.id().to_string()).collect())
}

/// Tells the cloud this computer's `keys`. A failure is counted, and the next pull finds the difference and sends them
/// again.
async fn send(hub: &Hub, base: &str, keys: &BTreeSet<String>) {
    let sent = cloud::call(hub, base, Method::POST, "/v1/host/network-keys", Some(&json!({"keys": keys}))).await;
    if let Err(error) = sent {
        tracing::warn!(error = format!("{error:#}"), "couldn't tell the cloud this computer's network keys");
        analytics::network_failed(hub, NetworkStage::OwnKeys);
    }
}

/// This computer joined or left a network, or one came up: the cloud hears its keys now, not with the next pull. In no
/// account there is nobody to tell.
pub fn changed(hub: &Arc<Hub>) {
    if owner::owner(&hub.store).is_none() {
        return;
    }
    let hub = hub.clone();
    tokio::spawn(async move {
        // The newest keys last, whichever change came first.
        let _one = hub.cloud.sending_keys.lock().await;
        let (Ok(base), Some(mine)) = (cloud::codync_url(&hub), mine(&hub)) else { return };
        send(&hub, &base, &mine).await;
    });
}

#[cfg(test)]
mod tests;
