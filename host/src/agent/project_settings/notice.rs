//! A project server that didn't start (`run`), told in the bot's chat.

use super::linked;
use super::run::Stage;
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{EntryKind, Lane};
use anyhow::{Context as _, Result};
use serde_json::{Map, json};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The same failing project server is told in the chat once in this long.
const FAILURE_QUIET: Duration = Duration::from_mins(10);

/// A project server reported by `run` as not started: told in the bot's chat, once in [`FAILURE_QUIET`] per server.
pub fn mcp_failed(hub: &Hub, bot: &str, name: &str, stage: Stage, error: &str) -> Result<()> {
    static TOLD: Mutex<Option<HashMap<(String, String), Instant>>> = Mutex::new(None);
    let cfg = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config).context("unknown bot")?;
    let project = linked(&cfg).context("the bot doesn't use project settings")?.to_owned();
    {
        let mut told = TOLD.locked();
        let told = told.get_or_insert_with(HashMap::new);
        let key = (bot.to_owned(), name.to_owned());
        if told.get(&key).is_some_and(|at| at.elapsed() < FAILURE_QUIET) {
            return Ok(());
        }
        told.insert(key, Instant::now());
    }
    let error = codync_agent::acp::truncate(error, 600);
    let text = format!("The project's MCP server {name} (.mcp.json in {project}) didn't start: {error}");
    let data = json!({"text": text, "style": "error"});
    hub.add_entry(&Lane::main(bot), EntryKind::Notice, hub.store.max_turn(bot), &data);
    analytics::capture(hub, Event::ProjectMcpFailed, Map::from_iter([("stage".to_owned(), json!(stage))]));
    Ok(())
}
