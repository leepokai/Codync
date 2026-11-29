//! Letters from this computer's bots and sessions to the account's cloud assistants (`chatgpt@cloud`): they wait in
//! the assistant's mailbox here (`remote::assistants::mailbox`) until it reads them through Codync's cloud
//! (docs/plans/cloud-assistant-addresses.md §2). Nothing crosses to the user's other computers: a bot elsewhere can't
//! write here, and a letter written here waits here.

use super::remote;
use crate::analytics::SessionAction;
use crate::hub::Hub;
use crate::network::sessions::{Mail, Session};
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};
use codync_network::AgentKind;
use serde_json::{Value, json};

/// What follows the `@` of a cloud assistant's address. Never a computer's: one called `cloud` is `x@cloud.<network>`.
const CLOUD: &str = "cloud";

/// The cloud assistant `to` names: `x@cloud` always, a bare `x` only when `bare` (after this computer's bots and
/// sessions had their turn).
pub(super) fn named(hub: &Hub, to: &str, bare: bool) -> Result<Option<Session>> {
    let sessions = &hub.network.sessions;
    match to.rsplit_once('@') {
        Some((name, at)) if at.eq_ignore_ascii_case(CLOUD) => sessions
            .cloud_by_address(&hub.store, name)
            .map(Some)
            .ok_or_else(|| anyhow!("no cloud assistant is called {name}@cloud: list_bots lists them")),
        None if bare => Ok(sessions.cloud_by_address(&hub.store, to)),
        _ => Ok(None),
    }
}

/// How a mailbox's owner signs a letter: a session's address, or `chatgpt@cloud`.
pub(super) fn shown(me: &Session) -> String {
    if me.kind == AgentKind::Cloud { format!("{}@{CLOUD}", me.address) } else { me.address.clone() }
}

/// Refuses a letter while cloud assistants are off here: what lands in its mailbox is read through the cloud.
fn admit(hub: &Hub, to: &Session) -> Result<()> {
    if super::assistant::enabled(&hub.store) {
        return Ok(());
    }
    crate::analytics::network_session(hub, SessionAction::Refused, to.kind);
    bail!(
        "Cloud assistants are off on this computer, so nothing can be left for {}: the user turns them on in Codync's settings.",
        shown(to)
    )
}

/// What its sender is told: who reads it, and when.
fn note(to: &Session) -> String {
    let label = to.title.as_deref().unwrap_or(&to.address);
    format!(
        "In its mailbox on this computer: it goes through Codync's cloud to {label} when it reads it, which is when the user next talks to it."
    )
}

/// One of this computer's bots writes to the cloud assistant `to`; its answer (`replyTo`) comes back as the bot's
/// reply turn, as a session's does.
pub(super) fn from_bot(
    hub: &std::sync::Arc<Hub>,
    source: &BotConfig,
    turn: &str,
    to: &Session,
    message: &str,
) -> Result<Value> {
    admit(hub, to)?;
    let mut v = remote::to_local_session(hub, source, turn, to, message)?;
    v["botId"] = shown(to).into();
    v["note"] = format!(
        "{} If it answers, the reply comes back to you as a new turn in your chat: don't wait or poll for it.",
        note(to)
    )
    .into();
    Ok(v)
}

/// A session here writes to the cloud assistant `to`; the assistant may answer it (`asked_by`) into its inbox.
pub(super) fn from_session(
    hub: &Hub,
    me: &Session,
    to: &Session,
    message: &str,
    reply_to: Option<&str>,
) -> Result<Value> {
    admit(hub, to)?;
    super::check_message(message)?;
    let id = super::mailbox::post(hub, to, Mail::new(None, &me.address, message, reply_to))?;
    hub.network.sessions.asked_cloud(&id, &to.key, &me.key);
    Ok(json!({
        "letterId": id, "to": shown(to), "status": "delivered",
        "note": format!("{} Its answer, if it writes one, comes to your inbox.", note(to)),
    }))
}

/// The session whose letter `letter` to the cloud assistant `me` was: the only mailbox here, but for bots' requests
/// (`remote::session_replied`), an assistant may write to, as an answer.
pub(super) fn asked_by(hub: &Hub, me: &Session, letter: &str) -> Option<Session> {
    let key = hub.network.sessions.cloud_asker(letter, &me.key)?;
    hub.network.sessions.by_key(&hub.store, &key)
}
