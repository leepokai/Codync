//! What of a project's settings failed: a server that didn't start (`run`), told in the bot's chat, and a hook,
//! counted.

use super::linked;
use super::run::Stage;
use crate::agent::server_notice::{self, Server};
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Context as _, Result};
use codync_agent::events::HookFailure;
use serde::Serialize;
use serde_json::{Map, json};
use std::path::Path;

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

/// Why a hook failed.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub(super) enum HookReason {
    /// It looked for a file in the bot's own folder: a project's hook that didn't run in the project.
    BotFolder,
    /// Its command isn't there.
    NotFound,
    Other,
}

impl HookReason {
    pub(super) fn of(failure: &HookFailure, own: &Path) -> Self {
        let real = dunce::canonicalize(own).unwrap_or_else(|_| own.to_owned());
        let names = |folder: &Path| failure.error.contains(&*folder.to_string_lossy());
        if names(own) || names(&real) {
            Self::BotFolder
        } else if failure.exit_code == Some(127) {
            Self::NotFound
        } else {
            Self::Other
        }
    }
}

/// Counts a hook that failed in the chat of a bot that uses its project's settings, once per event and reason a host
/// run.
pub fn hook_failed(hub: &Hub, cfg: &BotConfig, failure: &HookFailure) {
    if linked(cfg).is_none() {
        return;
    }
    let reason = HookReason::of(failure, Path::new(&cfg.cwd));
    tracing::warn!(bot = %cfg.id, event = failure.event, ?reason, exit = failure.exit_code, "a hook failed");
    if hub.project_settings.first_hook_failure(&cfg.id, &failure.event, reason) {
        let properties =
            Map::from_iter([("event".to_owned(), json!(failure.event)), ("reason".to_owned(), json!(reason))]);
        analytics::capture(hub, Event::ProjectHookFailed, properties);
    }
}
