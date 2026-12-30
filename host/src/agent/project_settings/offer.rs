//! The chat's offer to use a new default project's agent config, and its answer.

use super::{State, find, state};
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane};
use codync_agent::project_config::Found;
use serde_json::{Map, json};
use std::path::Path;

fn key(bot: &str) -> String {
    format!("project_settings.offer.{bot}")
}

/// After a save that took the bot from `before` (none: it's new) to `cfg`: a new default project with agent config
/// the user wasn't asked about gets an offer in the chat. The bot's snapshot is brought up to date too. Blocking.
pub fn offer(hub: &Hub, before: Option<&BotConfig>, cfg: &BotConfig) {
    {
        let lock = hub.project_settings.lock(&cfg.id);
        let _g = lock.locked();
        let Some(live) = hub.store.bot(&cfg.id).ok().flatten().filter(|row| !row.deleted) else { return };
        super::cache::refresh(hub, &live.config);
    }
    let Some((project, State::Ask)) = state(cfg) else { return };
    if before.and_then(crate::agent::workspace::default_project) == Some(project) {
        return;
    }
    let found = find(cfg, project);
    if found.is_empty() {
        return;
    }
    let detail = if cfg.backend == "pi" {
        "Pi can run project MCP servers and load skills and prompts only with saved Pi project trust."
    } else {
        "Codync links them into the bot's folder, so edits in the project apply here too."
    };
    let text = format!(
        "{} has its own agent settings: {}. Use them in this chat? {detail}",
        folder_name(project),
        listed(&found)
    );
    let data = json!({"text": text, "style": "info", "projectSettings": project});
    if let Some(entry) = hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.max_turn(&cfg.id), &data) {
        if let Err(error) = hub.store.kv_set(&key(&cfg.id), &entry.id) {
            tracing::warn!(error = format!("{error:#}"), "couldn't keep the project settings offer");
        }
        let properties = Map::from_iter([("files".to_owned(), found.len().into())]);
        analytics::capture(hub, Event::ProjectSettingsOffered, properties);
    }
}

/// The chat's open offer, answered: it shows what the user picked, and offers nothing more.
pub(super) fn answer(hub: &Hub, cfg: &BotConfig, on: bool) {
    let Some(id) = hub.store.kv_get(&key(&cfg.id)) else { return };
    if let Some(mut entry) = hub.store.entry(&id) {
        entry.data["projectSettingsAnswer"] = (if on { "on" } else { "off" }).into();
        hub.set_entry(&id, &entry.data);
    }
    forget(hub, &cfg.id);
}

/// The bot's open offer, if any, no longer kept.
pub(super) fn forget(hub: &Hub, bot: &str) {
    if let Err(error) = hub.store.kv_delete(&key(bot)) {
        tracing::warn!(error = format!("{error:#}"), "couldn't forget the project settings offer");
    }
}

/// "CLAUDE.md, .mcp.json, .claude/skills, +3".
pub(super) fn listed(found: &[Found]) -> String {
    const SHOWN: usize = 3;
    let names: Vec<&str> = found.iter().take(SHOWN).map(|f| f.path.as_str()).collect();
    match found.len().saturating_sub(SHOWN) {
        0 => names.join(", "),
        more => format!("{}, +{more}", names.join(", ")),
    }
}

pub(super) fn folder_name(project: &str) -> &str {
    Path::new(project).file_name().and_then(|n| n.to_str()).unwrap_or(project)
}
