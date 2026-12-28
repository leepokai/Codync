//! A project server that didn't start (`run`), told in the bot's chat.

use super::linked;
use super::run::Stage;
use crate::agent::server_notice::{self, Server};
use crate::analytics::{self, Event};
use crate::hub::Hub;
use anyhow::{Context as _, Result};
use serde_json::{Map, json};

/// A project server reported by `run` as not started: told in the bot's chat, once in a while per server
/// (`server_notice`).
pub fn mcp_failed(hub: &Hub, bot: &str, name: &str, stage: Stage, error: &str) -> Result<()> {
    let cfg = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config).context("unknown bot")?;
    let project = linked(&cfg).context("the bot doesn't use project settings")?.to_owned();
    let error = codync_agent::acp::truncate(error, 600);
    let text = format!("The project's MCP server {name} (.mcp.json in {project}) didn't start: {error}");
    if server_notice::tell(hub, bot, Server::Project, name, &text) {
        analytics::capture(hub, Event::ProjectMcpFailed, Map::from_iter([("stage".to_owned(), json!(stage))]));
    }
    Ok(())
}
