//! Scoped agent access (opt-in): what an agent's own MCP servers may ask of the host.
//!
//! By default every MCP server of a bot calls the host with the operator's token (`~/.codync/token`), so an
//! agent holds the operator's authority. With `setScopedAgents` on, the host instead hands each bot's servers a
//! *bot token* in a folder of its own (`agent-tokens/<bot>/token`), which authorizes only [`ALLOWED`] tools on
//! behalf of that one bot. Everything else, including methods and tools added later, is refused (default deny). The
//! design and its limits: `docs/features/scoped-agent-access.md`.

use crate::agent::bot::Cmd;
use crate::hub::Hub;
use crate::remote::crypto;
use crate::store::Store;
use anyhow::{Context, Result, bail};
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::OptionalExtension;
use sha2::Sha256;
use std::path::PathBuf;

/// The host setting (`kv`) that turns scoped mode on; absent means the operator-token behaviour.
const KV: &str = "scopedAgents";

/// The kv key of the per-enable salt every bot token is derived with.
const EPOCH: &str = "scopedAgentsEpoch";

/// What a bot token may call, as `(method, tools)`: the `chat` tools that reply and read (never the ones that
/// rewrite the bot's own instructions, agent or skills, spawn tasks or run dev servers, nor `send_file` and
/// `publish_artifact`, which make the host read any path the host's user can read), `team` (find a bot and hand
/// work to it) and `memory` (the bot's own memory). Routines, follow-ups, workflows, connectors, bot management,
/// computer control and every operator or host method are not here, and neither is a method or tool added later:
/// whatever this table doesn't name is refused (default deny).
pub const ALLOWED: &[(&str, &[&str])] = &[
    (
        "chatCall",
        &[
            "send_message",
            "react",
            "request_decision",
            "list_artifacts",
            "list_agents",
            "work_status",
            "recall_task",
            "list_dev_servers",
            "dev_server_logs",
        ],
    ),
    ("teamCall", &["list_bots"]),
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

/// Whether scoped mode is on. A failed read is an error, never "off": the caller must not fall back to the
/// operator-token servers because the store couldn't answer.
pub fn enabled(store: &Store) -> Result<bool> {
    Ok(store.kv_read(KV)?.as_deref() == Some("1"))
}

/// The epoch bot tokens are derived with. Missing or unreadable is an error, never an empty default.
fn epoch(store: &Store) -> Result<String> {
    store.kv_read(EPOCH)?.filter(|epoch| !epoch.is_empty()).context("scoped mode has no credential epoch")
}

/// What a started agent records of the mode its servers were made under (`agent::shim::Kept::scope`): [`OFF`], or `on:`
/// and the credential epoch. Unlike the bare flag it also tells apart two separate times the mode was on.
pub fn scope_of(store: &Store) -> Result<String> {
    if enabled(store)? { Ok(format!("on:{}", epoch(store)?)) } else { Ok(OFF.to_owned()) }
}

/// The record of a mode that is off. A record from before the field existed names no mode and reads as this one, as
/// scoped mode didn't exist then: every agent then ran the operator-token servers.
pub const OFF: &str = "off";

/// What is recorded when the mode couldn't be read as an agent started: never the current mode, so that agent isn't kept.
pub const UNKNOWN: &str = "unreadable";

/// Whether an agent started under `recorded` (`None`: a record from before the field) still has the servers and
/// tokens `current` calls for. A mode that couldn't be read (`None`) matches nothing: the agent isn't kept.
pub fn scope_unchanged(recorded: Option<&str>, current: Option<&str>) -> bool {
    let recorded = recorded.unwrap_or(OFF);
    recorded != UNKNOWN && current.is_some_and(|current| recorded == current)
}

/// Turns the mode on or off; whether that changed it. Every turn-on starts a new epoch, so a token of an earlier one
/// (a leaked copy, a file left on disk) never works again. The flag and the epoch are written in one transaction:
/// the mode is never on with an old epoch, and the epoch never changes without the mode.
pub fn set_enabled(store: &Store, on: bool) -> Result<bool> {
    store.with_immediate(|tx| {
        let was = tx.query_row("SELECT v FROM kv WHERE k = ?", [KV], |r| r.get::<_, String>(0)).optional()?.as_deref()
            == Some("1");
        let set = "INSERT INTO kv(k, v) VALUES(?1, ?2) ON CONFLICT(k) DO UPDATE SET v = ?2";
        if on && !was {
            tx.execute(set, [EPOCH, &uuid::Uuid::new_v4().to_string()])?;
        }
        tx.execute(set, [KV, if on { "1" } else { "0" }])?;
        Ok(was != on)
    })
}

/// After the mode changed, every running actor (bots and threads alike) gets [`Cmd::ScopeChanged`]: the MCP servers
/// and tokens its agent started with are those of the other mode. An idle agent stops at once; a turn in progress
/// finishes under the old mode, then the agent stops or restarts. An actor that doesn't run has nothing to restart.
pub fn restart_agents(hub: &Hub) {
    for id in hub.actor_ids() {
        let _ = hub.send_cmd(&id, Cmd::ScopeChanged);
    }
}

/// `<bot>.<mac>`: the mac is HMAC-SHA256 under the operator token over the epoch, the bot id and how often that id was
/// deleted, so the host keeps no table of bot tokens. A new epoch, rotating the operator token (after the host
/// restarts) or deleting the bot revokes it, and it stays revoked when the same id comes back (a group reply thread).
pub fn token_for(operator_token: &str, epoch: &str, bot: &str, deletions: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(operator_token.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(b"codync/agent-token/v2\0");
    mac.update(epoch.as_bytes());
    mac.update(b"\0");
    mac.update(bot.as_bytes());
    mac.update(b"\0");
    mac.update(deletions.to_string().as_bytes());
    format!("{bot}.{}", crypto::b64(&mac.finalize().into_bytes()))
}

/// The token of `bot` in the current epoch.
pub fn token_of(hub: &Hub, bot: &str) -> Result<String> {
    Ok(token_for(&hub.token, &epoch(&hub.store)?, bot, hub.store.deletions(bot)?))
}

/// The bot a presented bearer token speaks for, when scoped mode is on, the token is genuine and the bot exists.
pub fn bot_of(hub: &Hub, bearer: &str) -> Option<String> {
    let (bot, _) = bearer.rsplit_once('.')?;
    // Any failed read refuses the token (fail closed), with the error logged.
    let on = enabled(&hub.store)
        .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "couldn't read the scoped mode"))
        .ok()?;
    if !on {
        return None;
    }
    let expected = token_of(hub, bot)
        .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "couldn't derive a bot token"))
        .ok()?;
    let genuine = crypto::ct_eq(bearer.as_bytes(), expected.as_bytes());
    (genuine && hub.store.bot(bot).ok().flatten().is_some_and(|row| !row.deleted)).then(|| bot.to_owned())
}

/// Sets `token` as `CODYNC_TOKEN` in the environment of each of `servers` that `exe` runs (Codync's own), replacing
/// any value there. The server prefers that variable to the token file (`mcp::local_token`), so what the agent's
/// own environment or the sandbox would give it never stands in for the bot's token.
pub fn give_token(token: &str, exe: &std::path::Path, servers: &mut serde_json::Value) {
    let exe = exe.to_string_lossy();
    for server in servers.as_array_mut().into_iter().flatten() {
        if server["command"].as_str() != Some(exe.as_ref()) {
            continue;
        }
        let entry = serde_json::json!({"name": crate::sandbox::TOKEN_ENV, "value": token});
        let env = server["env"].as_array_mut();
        match env {
            Some(env) => {
                env.retain(|e| e["name"] != crate::sandbox::TOKEN_ENV);
                env.push(entry);
            }
            None => server["env"] = serde_json::json!([entry]),
        }
    }
}

/// Whether a bot id can be one folder name: letters, digits, `-` and `_`, plus dots between them (a group reply
/// thread's id is `thread-room-<group>.<member>`), so no `.` / `..` component, leading or trailing dot, or separator.
fn names_a_folder(bot: &str) -> bool {
    !bot.is_empty()
        && bot
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
}

/// The folder under the data folder that holds the bot token folders. Not `agents`, which the sandbox opens for
/// reading (it holds the installed agent programs): a sandboxed agent mustn't be able to read another bot's token.
pub const TOKEN_FOLDERS: &str = "agent-tokens";

/// The folder a bot's MCP servers use as their data directory, holding only its bot token. Written 0600 each time
/// the servers are described, so a rotated operator token or a turned-off mode never leaves a usable file.
pub fn home_for(hub: &Hub, bot: &str) -> Result<PathBuf> {
    if !names_a_folder(bot) {
        bail!("`{bot}` can't name a folder");
    }
    let parent = crate::service::data_dir().join(TOKEN_FOLDERS);
    // Neither the parent nor the bot's folder may be a link: checked before anything is created through them.
    for folder in [&parent, &parent.join(bot)] {
        if std::fs::symlink_metadata(folder).is_ok_and(|m| m.file_type().is_symlink()) {
            bail!("`{}` is a symlink", folder.display());
        }
        std::fs::create_dir_all(folder)?;
    }
    let dir = parent.join(bot);
    write_private(&dir.join("token"), &token_of(hub, bot)?)?;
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
