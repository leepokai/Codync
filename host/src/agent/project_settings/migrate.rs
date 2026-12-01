//! At host start, once (kv `project_settings.migrated`): every bot that already has a project with agent config of
//! its own starts using it, without asking. Those bots' chats ran in their project before they moved to their own
//! folders (`hub::projects::migrate`) and read these files there, so this gives back what they had; asking each of
//! many bots would be one question many times over. Each chat says so once, and its settings turn it off.

use super::{State, folder_name, listed, state};
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{EntryKind, Lane, ProjectChoice};
use anyhow::Result;
use serde_json::{Map, json};
use std::path::Path;

const DONE: &str = "project_settings.migrated";

pub(crate) fn migrate(hub: &Hub) {
    if hub.store.kv_get(DONE).is_some() {
        return;
    }
    match migrate_all(hub) {
        Ok(count) => {
            if count > 0 {
                let properties = Map::from_iter([("count".to_owned(), count.into())]);
                analytics::capture(hub, Event::ProjectSettingsMigrated, properties);
            }
            if let Err(error) = hub.store.kv_set(DONE, "1") {
                tracing::warn!(error = format!("{error:#}"), "couldn't mark the project settings migration done");
            }
        }
        Err(error) => tracing::error!(error = format!("{error:#}"), "couldn't turn on project agent settings"),
    }
}

/// How many bots it turned on.
fn migrate_all(hub: &Hub) -> Result<usize> {
    let mut count = 0;
    for row in hub.store.bots()?.into_iter().filter(|row| !row.deleted) {
        let mut cfg = row.config;
        let Some((project, State::Ask)) = state(&cfg) else { continue };
        let found = codync_agent::project_config::find(Path::new(project));
        if found.is_empty() {
            continue;
        }
        let text = format!(
            "This chat uses {}'s own agent settings again ({}), linked from the project so your edits there apply here. Turn it off in the bot's settings.",
            folder_name(project),
            listed(&found)
        );
        cfg.project_settings = Some(ProjectChoice { project: project.to_owned(), on: true });
        {
            let _g = hub.emit_lock.locked();
            hub.store.save_bot(&cfg)?;
        }
        super::sync(hub, &cfg);
        super::answer_offer(hub, &cfg, true);
        let data = json!({"text": text, "style": "info"});
        hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.max_turn(&cfg.id), &data);
        count += 1;
    }
    if count > 0 {
        tracing::info!(bots = count, "turned on project agent settings for bots with a project");
    }
    Ok(count)
}
