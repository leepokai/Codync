//! Scoped agent access (opt-in): what an agent's own MCP servers may ask of the host.
//!
//! By default every MCP server of a bot calls the host with the operator's token (`~/.codync/token`), so an
//! agent holds the operator's authority. With `setScopedAgents` on, the host instead hands each bot's servers a
//! *bot token* in a folder of its own (`agents/<bot>/token`), which authorizes only [`ALLOWED`] tools on
//! behalf of that one bot. Everything else, including methods and tools added later, is refused (default deny). The
//! design and its limits: `docs/features/scoped-agent-access.md`.

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::remote::crypto;
use crate::store::Store;
use anyhow::{Result, bail};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::path::PathBuf;

/// The host setting (`kv`) that turns scoped mode on; absent means the operator-token behaviour.
const KV: &str = "scopedAgents";

/// The kv key of the per-enable salt every bot token is derived with.
const EPOCH: &str = "scopedAgentsEpoch";

/// What a bot token may call, as `(method, tools)`: the `chat` tools that reply, share and read (never the ones that
/// rewrite the bot's own instructions, agent or skills, spawn tasks or run dev servers), `team` (find a bot and hand
/// work to it) and `memory` (the bot's own memory). Routines, follow-ups, workflows, connectors, bot management,
/// computer control and every operator or host method are not here, and neither is a method or tool added later:
/// whatever this table doesn't name is refused (default deny).
pub const ALLOWED: &[(&str, &[&str])] = &[
    (
        "chatCall",
        &[
            "send_message",
            "send_file",
            "react",
            "request_decision",
            "publish_artifact",
            "list_artifacts",
            "list_agents",
            "work_status",
            "recall_task",
            "list_dev_servers",
            "dev_server_logs",
        ],
    ),
    ("teamCall", &["list_bots", "message_bot"]),
    // `read_memory` and `edit_memory` with `"shared": true` reach the memory layer all the user's bots share, for a bot
    // that uses it (`memory::shared`: on for managed bots by default, a bot setting). Known limit, policy unchanged.
    ("memoryCall", &["search_memory", "search_history", "read_memory", "edit_memory"]),
];

/// Whether a bot token may call `tool` of `method`.
pub fn allows(method: &str, tool: Option<&str>) -> bool {
    let tools = ALLOWED.iter().find(|(allowed, _)| *allowed == method).map(|(_, tools)| *tools);
    matches!((tools, tool), (Some(tools), Some(tool)) if tools.contains(&tool))
}

/// Whether a bot token may call `method` at all (the tool is checked by [`allows`]).
pub fn allows_method(method: &str) -> bool {
    ALLOWED.iter().any(|(allowed, _)| *allowed == method)
}

pub fn enabled(store: &Store) -> bool {
    store.kv_get(KV).as_deref() == Some("1")
}

/// Turns the mode on or off; whether that changed it. Every turn-on starts a new epoch, so a token of an earlier one
/// (a leaked copy, a file left on disk) never works again.
pub fn set_enabled(store: &Store, on: bool) -> Result<bool> {
    let changed = enabled(store) != on;
    if on && changed {
        store.kv_set(EPOCH, &uuid::Uuid::new_v4().to_string())?;
    }
    store.kv_set(KV, if on { "1" } else { "0" })?;
    Ok(changed)
}

/// After the mode changed, every running actor (bots and threads alike) gets [`Cmd::ScopeChanged`]: the MCP servers
/// and tokens its agent started with are those of the other mode. An idle agent stops at once; a turn in progress
/// finishes under the old mode, then the agent stops or restarts. An actor that doesn't run has nothing to restart.
pub fn restart_agents(hub: &Hub) {
    for id in hub.actor_ids() {
        let _ = hub.send_cmd(&id, Cmd::ScopeChanged);
    }
}

/// `<bot>.<mac>`: the mac is HMAC-SHA256 under the operator token over the epoch and the bot id, so the host keeps
/// no table of bot tokens. A new epoch, rotating the operator token (after the host restarts) or deleting the bot
/// revokes it.
pub fn token_for(operator_token: &str, epoch: &str, bot: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(operator_token.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(b"codync/agent-token/v2\0");
    mac.update(epoch.as_bytes());
    mac.update(b"\0");
    mac.update(bot.as_bytes());
    format!("{bot}.{}", crypto::b64(&mac.finalize().into_bytes()))
}

/// The token of `bot` in the current epoch.
pub fn token_of(hub: &Hub, bot: &str) -> String {
    token_for(&hub.token, &hub.store.kv_get(EPOCH).unwrap_or_default(), bot)
}

/// The bot a presented bearer token speaks for, when scoped mode is on, the token is genuine and the bot exists.
pub fn bot_of(hub: &Hub, bearer: &str) -> Option<String> {
    let (bot, _) = bearer.rsplit_once('.')?;
    let genuine = crypto::ct_eq(bearer.as_bytes(), token_of(hub, bot).as_bytes());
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
    if std::fs::symlink_metadata(&dir)?.file_type().is_symlink() {
        bail!("`{}` is a symlink", dir.display());
    }
    write_private(&dir.join("token"), &token_of(hub, bot))?;
    Ok(dir)
}

/// Creates (or replaces the content of) `file` readable by its owner only from the first byte. The text goes to a
/// new file beside it that is then renamed over it, so a symlink planted at `file` is replaced, never followed.
fn write_private(file: &std::path::Path, text: &str) -> Result<()> {
    use std::io::Write;
    let temp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written =
        options.open(&temp).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|()| std::fs::rename(&temp, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    Ok(written?)
}

#[cfg(test)]
pub(super) mod tests;
