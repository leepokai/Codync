//! The harnesses' own MCP servers, left out on a test's host ([`crate::test_host::users_mcp_servers`]): a session there
//! gets the servers Codync sends alone (its own, the bot's connectors, its linked project's), so whatever starts an
//! agent there, it can't act on the user's real accounts through theirs. How each harness's are left out, and which
//! can't be, is the agent crate's (`codync_agent::own_servers`).

use crate::test_host;
use anyhow::{Context, Result};
use codync_agent::own_servers;
use serde_json::Value;
use std::path::PathBuf;

/// Leaves harness `backend`'s own servers out of one launch in `cwd`, on a test's host: its environment and its ACP
/// `commands`. Claude Code's also takes [`claude_options`].
pub async fn apply(backend: &str, cwd: &str, env: &mut Vec<(String, String)>, commands: &mut [String]) -> Result<()> {
    if test_host::users_mcp_servers() {
        return Ok(());
    }
    let (id, read_env, folder) = (backend.to_owned(), env.clone(), PathBuf::from(cwd));
    let configured = tokio::task::spawn_blocking(move || own_servers::configured(&id, &read_env, &folder))
        .await
        .context("couldn't read which MCP servers the agent has of its own")?;
    own_servers::turn_off(backend, &configured, env, commands);
    Ok(())
}

/// Leaves Claude Code's own servers out of a session, by its `options`, on a test's host.
pub fn claude_options(options: &mut Value) {
    if !test_host::users_mcp_servers() {
        own_servers::claude_options_off(options);
    }
}
