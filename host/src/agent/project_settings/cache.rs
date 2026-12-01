//! Each bot's `projectSettings` as its snapshot carries it. Building it scans the project and reads config files, and
//! a snapshot is built under `Hub::emit_lock` (every event of every bot waits on it), so snapshots read it from here
//! and never touch the disk: [`refresh`] builds it on a blocking thread whenever what it shows may have changed
//! (`sync`: an answer, an agent start, the migration; `offer`: every create or update of a bot). A snapshot of a bot
//! whose config changed since (or never seen) shows the last value it had, or null, and a blocking refresh then
//! sends the bot again.

use super::{state, wire};
use crate::LockExt;
use crate::hub::Hub;
use crate::store::BotConfig;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// The bots' `projectSettings`, by bot id.
#[derive(Default)]
pub struct Cache {
    bots: Mutex<HashMap<String, Cached>>,
}

struct Cached {
    /// What of the bot's config it was built from ([`inputs`]).
    inputs: Value,
    wire: Value,
    /// A refresh is on its way.
    refreshing: bool,
}

/// What of a bot's config its `projectSettings` depends on: when this changes, the cached one is stale.
fn inputs(cfg: &BotConfig) -> Value {
    let logins = |f: &crate::store::Fallback| json!([f.backend, f.login_profile]);
    json!({
        "cwd": cfg.cwd,
        "project": cfg.projects.first(),
        "choice": cfg.project_settings,
        "backend": cfg.backend,
        "loginProfile": cfg.login_profile,
        "connectors": cfg.connectors,
        "fallbacks": cfg.fallbacks.iter().map(logins).collect::<Vec<_>>(),
        "threadAgent": cfg.thread_agent.as_ref().map(logins),
    })
}

impl Cache {
    /// The bot is gone: its value with it.
    pub(super) fn forget(&self, id: &str) {
        self.bots.locked().remove(id);
    }
}

/// Builds `cfg`'s `projectSettings` and keeps it. Blocking.
pub(super) fn refresh(hub: &Hub, cfg: &BotConfig) {
    let built = wire(&hub.store, cfg);
    hub.project_settings
        .bots
        .locked()
        .insert(cfg.id.clone(), Cached { inputs: inputs(cfg), wire: built, refreshing: false });
}

/// `cfg`'s `projectSettings` for its snapshot, without touching the disk: the cached one, or while it's stale the
/// last one (null at first) and a refresh on a blocking thread that sends the bot again once it differs.
pub(crate) fn snapshot(hub: &Hub, cfg: &BotConfig) -> Value {
    if state(cfg).is_none() {
        return Value::Null;
    }
    let now = inputs(cfg);
    let last = {
        let mut bots = hub.project_settings.bots.locked();
        let cached = bots.entry(cfg.id.clone()).or_insert_with(|| Cached {
            inputs: Value::Null,
            wire: Value::Null,
            refreshing: false,
        });
        if cached.inputs == now || cached.refreshing {
            return cached.wire.clone();
        }
        cached.refreshing = true;
        cached.wire.clone()
    };
    let Some(hub) = hub.me() else { return last };
    let (cfg, before) = (cfg.clone(), last.clone());
    let work = move || {
        refresh(&hub, &cfg);
        let changed = hub.project_settings.bots.locked().get(&cfg.id).is_some_and(|c| c.wire != before);
        if changed {
            hub.emit_bot(&cfg.id);
        }
    };
    spawn_blocking(work);
    last
}

/// Runs `work` on the runtime's blocking threads, or a thread of its own outside one.
fn spawn_blocking(work: impl FnOnce() + Send + 'static) {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn_blocking(work)),
        Err(_) => drop(std::thread::spawn(work)),
    }
}
