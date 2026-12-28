//! Letters from this computer's bots and sessions to the account's cloud assistants (`chatgpt@cloud`): they wait in
//! the assistant's mailbox here (`remote::assistants::mailbox`) until it reads them through Codync's cloud
//! (docs/plans/cloud-assistant-addresses.md §2). Nothing crosses to the user's other computers: a bot elsewhere can't
//! write here, and a letter written here waits here.

use super::remote;
use crate::hub::Hub;
use crate::network::CLOUD;
use crate::network::sessions::{Mail, Session};
use crate::store::BotConfig;
use anyhow::{Result, anyhow};
use codync_network::AgentKind;
use serde_json::{Value, json};

/// The mailbox here `to` names, if any: the cloud assistant `x@cloud` always; else, unless it names one of this
/// computer's bots (a bot's id or address name wins, `team::names_bot`), a session here by its address, then a cloud
/// assistant by its bare one. Bots on the user's other computers come after (`Network::recipient`).
pub(super) fn mailbox_named(hub: &Hub, to: &str) -> Result<Option<Session>> {
    let sessions = &hub.network.sessions;
    if let Some((name, at)) = to.rsplit_once('@')
        && at.eq_ignore_ascii_case(CLOUD)
    {
        return sessions
            .cloud_by_address(&hub.store, name)
            .map(Some)
            .ok_or_else(|| anyhow!("no cloud assistant is called {name}@cloud: list_bots lists them"));
    }
    if super::names_bot(hub, to) {
        return Ok(None);
    }
    let bare_cloud = || (!to.contains('@')).then(|| sessions.cloud_by_address(&hub.store, to)).flatten();
    Ok(sessions.by_address(&hub.store, to).or_else(bare_cloud))
}

/// How a mailbox's owner signs a letter: a session's address, or `chatgpt@cloud`.
pub(super) fn shown(me: &Session) -> String {
    if me.kind == AgentKind::Cloud { format!("{}@{CLOUD}", me.address) } else { me.address.clone() }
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
