//! At host start, once (kv `projects.sharedMemoryUnstamped`): the `sharedMemory: false` an earlier move to the bot's
//! own folder (`migrate`) stamped is taken back.

use super::migrate::{BACKUP_PREFIX, backups_dir};
use crate::LockExt;
use crate::analytics::Event;
use crate::hub::Hub;
use anyhow::{Context as _, Result};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;

/// Set once the stamp is taken back.
const UNSTAMPED: &str = "projects.sharedMemoryUnstamped";

/// An earlier host stamped `sharedMemory: false` on each bot it moved, as "yours" then followed the folder. Every bot
/// uses "yours" now unless the user turned it off, so a bot whose backup (`back_up`) had no `sharedMemory` and is
/// still `false` gets it unset again, with the threads it opened since. A bot that had a value in the backup, or isn't
/// in one, stays as it is; one the user turned off after its move can't be told from a stamped one and is unset too.
pub(crate) fn unstamp_shared_memory(hub: &Hub) {
    crate::hub::once::once(
        hub,
        UNSTAMPED,
        Event::SharedMemoryUnstamped,
        "take back the shared memory stamp",
        unstamp_all,
    );
}

/// The bots a move stamped, read from every backup, each unset again with its threads, whose sessions then hear it
/// is on, as after `updateBot`. How many bots changed.
fn unstamp_all(hub: &Hub) -> Result<usize> {
    let stamped = stamped(&backups_dir());
    let mut unset = HashSet::new();
    let mut switched = Vec::new();
    {
        let _g = hub.emit_lock.locked();
        for row in hub.store.bots()? {
            let mut cfg = row.config;
            if row.deleted || cfg.shared_memory != Some(false) || !stamped.contains(&cfg.id) {
                continue;
            }
            cfg.shared_memory = None;
            hub.store.save_bot(&cfg)?;
            unset.insert(cfg.id.clone());
            switched.push(cfg);
        }
        // A thread took its bot's value when it started (`work::as_thread`).
        for row in hub.store.thread_bots()? {
            let mut cfg = row.config;
            if cfg.shared_memory == Some(false) && cfg.thread_of.as_ref().is_some_and(|bot| unset.contains(bot)) {
                cfg.shared_memory = None;
                hub.store.save_bot(&cfg)?;
                switched.push(cfg);
            }
        }
    }
    // Outside the emit lock: it emits.
    for cfg in &switched {
        crate::chat::memory::shared_switched(hub, cfg);
    }
    if !unset.is_empty() {
        tracing::info!(bots = unset.len(), "bots moved from a project use the shared memory again");
    }
    Ok(unset.len())
}

/// A bot as a move's backup has it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Backed {
    id: String,
    #[serde(default)]
    shared_memory: Option<bool>,
}

#[derive(Deserialize)]
struct Backup {
    #[serde(default)]
    bots: Vec<Backed>,
}

/// The ids of the bots in the move's backups in `dir` that had no `sharedMemory` of their own. A backup that can't
/// be read is logged and left out.
fn stamped(dir: &Path) -> HashSet<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return HashSet::new() };
    let mut ids = HashSet::new();
    for path in entries.filter_map(|entry| entry.ok().map(|e| e.path())) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if !name.starts_with(BACKUP_PREFIX) || path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let backup = std::fs::read(&path)
            .context("reading")
            .and_then(|bytes| serde_json::from_slice::<Backup>(&bytes).context("parsing"));
        match backup {
            Ok(backup) => ids.extend(backup.bots.into_iter().filter(|b| b.shared_memory.is_none()).map(|b| b.id)),
            Err(error) => tracing::warn!(error = format!("{error:#}"), backup = %path.display(), "skipped a backup"),
        }
    }
    ids
}
