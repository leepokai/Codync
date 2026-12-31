//! The gate for Codync's own actions a bot asks for (a dev server, a team change): they go ahead by themselves only
//! where its mode asks nothing and no ceiling holds it (`Ceilings::own_action`); otherwise the user allows each on an
//! approval card in the bot's chat, a stored action (`crate::actions`).

use crate::hub::Hub;
use crate::store::{EntryKind, Lane};
use serde_json::Value;
use std::time::Duration;

/// How long an action waits for the user's answer on its approval card: less than Codex's MCP tool timeout (300 s;
/// Codync's Codex adapter sets none for Codync's servers), which gives up on a call without telling the server.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(270);
/// What every client shows of an approval card's details (their `PermissionCard`s cut it there), in UTF-16 units.
pub const MAX_CARD_DETAIL: usize = 2000;

/// One of Codync's own actions a bot asks for (`own_action_approval`'s `action`).
#[derive(Clone, Copy, Debug)]
pub enum OwnAction {
    DevServer,
    Team,
    Workflow,
}

/// How an [`OwnAction`] is approved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approved {
    /// The bot's mode asks nothing (Bypass permissions, Full access, YOLO, Approve automatically): no card.
    Mode,
    /// Its mode may ask: a card.
    Card,
    /// A network rule's ceiling holds a bot whose mode asks nothing: a card.
    Ceiling,
}

/// Record the action in the caller’s active chat.
pub(crate) fn notice(hub: &Hub, bot: &str, data: &Value) {
    let lane = hub.runtime(bot).lane.unwrap_or_else(|| Lane::main(bot));
    hub.add_entry(&lane, EntryKind::Notice, hub.store.max_turn(bot), data);
}
