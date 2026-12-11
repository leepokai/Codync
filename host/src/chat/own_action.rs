//! The gate for Codync's own actions a bot asks for (a dev server, a team change): they go ahead by themselves only
//! where its mode asks nothing and no ceiling holds it (`Ceilings::own_action`); otherwise the user allows each on an
//! approval card in the bot's chat.

use crate::agent::bot::Cmd;
use crate::chat::manage::Refused;
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, bail};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::Instant;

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

/// Unless `source`'s mode approves `action` (`Ceilings::own_action`), it waits for the user's Allow on an approval card
/// in its chat, until `deadline` (the call's whole budget, at most [`APPROVAL_TIMEOUT`] from its start). How it was
/// approved.
pub(crate) async fn approve(
    hub: &Hub,
    source: &BotConfig,
    action: OwnAction,
    title: String,
    detail: String,
    deadline: Instant,
) -> Result<Approved> {
    let how = hub.ceilings.own_action(source);
    crate::analytics::own_action_approval(hub, action, how);
    if how == Approved::Mode {
        return Ok(how);
    }
    approve_card(hub, source, title, detail, deadline).await?;
    Ok(how)
}

/// A destructive action (such as deleting a bot) never skips its card: even when the bot's mode asks nothing,
/// it waits for the user's Allow.
pub(crate) async fn approve_destructive(
    hub: &Hub,
    source: &BotConfig,
    title: String,
    detail: String,
    deadline: Instant,
) -> Result<()> {
    approve_card(hub, source, title, detail, deadline).await
}

async fn approve_card(hub: &Hub, source: &BotConfig, title: String, detail: String, deadline: Instant) -> Result<()> {
    if detail.encode_utf16().count() > MAX_CARD_DETAIL {
        bail!(
            "this change is too long for its approval card to show in full (at most {MAX_CARD_DETAIL} characters): \
             shorten the instructions or routines, or make it in smaller changes"
        );
    }
    let (reply, answer) = oneshot::channel();
    hub.send_cmd(&source.id, Cmd::Approve { title, detail, reply })?;
    let why = match tokio::time::timeout_at(deadline, answer).await {
        Ok(Ok(true)) => return Ok(()),
        Ok(_) => "the user didn't allow this change; nothing changed",
        Err(_) => "the user didn't answer the approval card in time; nothing changed",
    };
    Err(Refused::error("denied", why.to_owned()))
}
