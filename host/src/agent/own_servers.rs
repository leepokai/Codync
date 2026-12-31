//! Apply the bot’s preference to each launch, including fallback and side jobs. A test host can
//! still suppress the user's servers even for bots that keep them. Codync supplies its own separately.

use crate::store::BotConfig;
use crate::test_host;
use anyhow::{Context, Result};
use codync_agent::own_servers;
use serde_json::Value;
use std::path::PathBuf;

fn keep(cfg: &BotConfig) -> bool {
    cfg.harness_mcp && test_host::users_mcp_servers()
}

/// Claude Code also takes [`claude_options`].
pub async fn apply(cfg: &BotConfig, cwd: &str, env: &mut Vec<(String, String)>, commands: &mut [String]) -> Result<()> {
    if keep(cfg) {
        return Ok(());
    }
    let (id, read_env, folder) = (cfg.backend.clone(), env.clone(), PathBuf::from(cwd));
    let configured = tokio::task::spawn_blocking(move || own_servers::configured(&id, &read_env, &folder))
        .await
        .context("couldn't read which MCP servers the agent has of its own")?;
    own_servers::turn_off(&cfg.backend, &configured, env, commands);
    Ok(())
}

/// Leaves Claude Code's own servers out of a session, by its `options`.
pub fn claude_options(cfg: &BotConfig, options: &mut Value) {
    if !keep(cfg) {
        own_servers::claude_options_off(options);
    }
}
