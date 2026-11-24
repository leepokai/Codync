//! Scoped agent access (opt-in): what an agent's own MCP servers may ask of the host.
//!
//! By default every MCP server of a bot calls the host with the operator's token (`~/.codync/token`), so an
//! agent holds the operator's authority. With `setScopedAgents` on, the host instead hands each bot's servers a
//! *bot token* in a folder of its own (`agents/<bot>/token`), which authorizes only [`ALLOWED`] methods on
//! behalf of that one bot. Everything else, including methods added later, is refused (default deny). The
//! design and its limits: `docs/features/scoped-agent-access.md`.

use crate::hub::Hub;
use crate::remote::crypto;
use crate::store::Store;
use anyhow::{Result, bail};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::path::PathBuf;

/// The host setting (`kv`) that turns scoped mode on; absent means the operator-token behaviour.
const KV: &str = "scopedAgents";

/// The only methods a bot token may call: the `chat` tools (replies, files, artifacts), `team` (find a bot and hand
/// work to it) and `memory` (the bot's own memory). Routines, follow-ups, workflows, connectors, bot
/// management, computer control and every operator or host method are not here.
pub const ALLOWED: &[&str] = &["chatCall", "teamCall", "memoryCall"];

pub fn enabled(store: &Store) -> bool {
    store.kv_get(KV).as_deref() == Some("1")
}

pub fn set_enabled(store: &Store, on: bool) -> Result<()> {
    store.kv_set(KV, if on { "1" } else { "0" })
}

/// `<bot>.<mac>`: the mac is HMAC-SHA256 under the operator token over the bot id, so the host keeps no table
/// of bot tokens. Rotating the operator token, turning scoped mode off or deleting the bot revokes it.
pub fn token_for(operator_token: &str, bot: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(operator_token.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(b"codync/agent-token/v1\0");
    mac.update(bot.as_bytes());
    format!("{bot}.{}", crypto::b64(&mac.finalize().into_bytes()))
}

/// The bot a presented bearer token speaks for, when scoped mode is on, the token is genuine and the bot exists.
pub fn bot_of(hub: &Hub, bearer: &str) -> Option<String> {
    let (bot, _) = bearer.rsplit_once('.')?;
    let genuine = crypto::ct_eq(bearer.as_bytes(), token_for(&hub.token, bot).as_bytes());
    (genuine && enabled(&hub.store) && hub.store.bot(bot).ok().flatten().is_some_and(|row| !row.deleted))
        .then(|| bot.to_owned())
}

/// The folder a bot's MCP servers use as their data directory, holding only its bot token. Written 0600 each time
/// the servers are described, so a rotated operator token or a turned-off mode never leaves a usable file.
pub fn home_for(hub: &Hub, bot: &str) -> Result<PathBuf> {
    if bot.is_empty() || !bot.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
        bail!("`{bot}` can't name a folder");
    }
    let dir = crate::service::data_dir().join("agents").join(bot);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("token");
    std::fs::write(&file, token_for(&hub.token, bot))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(dir)
}

#[cfg(test)]
pub(super) mod tests;
