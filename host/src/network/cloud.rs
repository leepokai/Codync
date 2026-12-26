//! Which computers in a network are cloud computers: machines whose provider can use whatever they may. Giving a bot on
//! one access to this computer (files, shell, the screen) first says so
//! ([cloud computers](../../../docs/features/remote-computers/cloud-computers.md)). The computer that lets one in knows it
//! for one and tells the others; what is known is kept here, so it holds while this computer is offline or signed out.

use super::{Slot, saved};
use crate::hub::Hub;
use codync_network::CloudMember;

/// The member with key `computer_id` in `network` (this computer's id for it), when it is a cloud computer.
pub fn of(hub: &Hub, network: &str, computer_id: &str) -> Option<CloudMember> {
    let slot = hub.network.slots().into_iter().find(|s| s.id == network)?;
    slot.node.clouds().into_iter().find(|c| c.id.to_string() == computer_id)
}

/// Keeps what `slot`'s node knows, for the next start; a computer that left the network goes.
pub fn keep(hub: &Hub, slot: &Slot) {
    let members = slot.node.directory();
    let mut known = slot.node.clouds();
    known.retain(|c| members.iter().any(|p| p.id == c.id && !p.me));
    known.sort_by_key(|c| c.id);
    if saved::load(&hub.store).iter().any(|s| s.id == slot.id && s.clouds == known) {
        return;
    }
    if let Err(error) = saved::update(&hub.store, &slot.id, |saved| saved.clouds = known) {
        tracing::warn!(error = format!("{error:#}"), "couldn't keep which computers are cloud computers");
        crate::analytics::network_failed(hub, crate::analytics::NetworkStage::KeepClouds);
    }
}

/// [`warning`] where the provider isn't known, as the apps' phrase.
pub const UNNAMED: &str = "{computer} is a cloud computer. Its provider could use this access too, not only your bot: allow it only if you trust them.";

/// What to know before a bot on cloud computer `computer` gets access to this one.
pub fn warning(cloud: &CloudMember, computer: &str) -> String {
    match &cloud.provider {
        Some(provider) => format!(
            "{computer} is a cloud computer at {provider}. {provider} could use this access too, not only your bot: allow it only if you trust them."
        ),
        None => UNNAMED.replace("{computer}", computer),
    }
}
