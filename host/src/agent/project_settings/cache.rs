//! Each bot's `projectSettings` as its snapshot carries it. Building it scans the project and reads config files, and
//! a snapshot is built under `Hub::emit_lock` (every event of every bot waits on it), so snapshots read it from here
//! and never touch the disk: [`refresh`] builds it on a blocking thread whenever what it shows may have changed
//! (`sync`: an answer, a session opening, the migration; `offer`: every create or update of a bot). A snapshot of a bot
//! whose config changed since (or never seen) shows the last value it had, or null, and a blocking refresh then
//! sends the bot again.

use super::notice::HookReason;
use super::{state, wire};
use crate::LockExt;
use crate::analytics::LinkFailure;
use crate::hub::Hub;
use crate::store::BotConfig;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// The bots' `projectSettings` cache and per-bot locks that serialize settings changes, link syncs, and cleanup.
#[derive(Default)]
pub struct Cache {
    bots: Mutex<HashMap<String, Cached>>,
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The bots whose links failed for a reason this host run, reported once: every session that opens syncs again.
    reported: Mutex<HashSet<(String, LinkFailure)>>,
    /// The bots' hooks that failed this host run, by event and reason, reported once: a hook runs at every tool call.
    hooks: Mutex<HashSet<(String, String, HookReason)>>,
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
        "dreamAgent": cfg.dream_agent.as_ref().map(logins),
    })
}

impl Cache {
    /// Per-bot lock serializing `set`, `sync`, `offer`, `forget`, and background snapshot refreshes.
    /// Always acquired before `Hub::emit_lock`, never while holding it.
    pub(super) fn lock(&self, id: &str) -> Arc<Mutex<()>> {
        self.locks.locked().entry(id.to_owned()).or_default().clone()
    }

    /// Drops the per-bot lock entry after a deleted bot's cleanup finishes, when no other waiter holds it.
    pub(super) fn release_lock(&self, id: &str, lock: Arc<Mutex<()>>) {
        let mut locks = self.locks.locked();
        if locks.get(id).is_some_and(|entry| Arc::ptr_eq(entry, &lock) && Arc::strong_count(entry) == 2) {
            locks.remove(id);
        }
        drop(locks);
        drop(lock);
    }

    /// The bot is gone: its value with it.
    pub(super) fn forget(&self, id: &str) {
        self.bots.locked().remove(id);
        self.reported.locked().retain(|(bot, _)| bot != id);
        self.hooks.locked().retain(|(bot, ..)| bot != id);
    }

    /// Whether `id`'s links failing for `reason` is news this host run, noting it.
    pub(super) fn first_failure(&self, id: &str, reason: LinkFailure) -> bool {
        self.reported.locked().insert((id.to_owned(), reason))
    }

    /// Whether a hook of `id`'s failing on `event` for `reason` is news this host run, noting it.
    pub(super) fn first_hook_failure(&self, id: &str, event: &str, reason: HookReason) -> bool {
        self.hooks.locked().insert((id.to_owned(), event.to_owned(), reason))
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
    let (id, before) = (cfg.id.clone(), last.clone());
    let work = move || {
        let lock = hub.project_settings.lock(&id);
        let _g = lock.locked();
        let Some(live) = hub.store.bot(&id).ok().flatten().filter(|row| !row.deleted) else {
            hub.project_settings.forget(&id);
            return;
        };
        refresh(&hub, &live.config);
        let changed = hub.project_settings.bots.locked().get(&id).is_some_and(|c| c.wire != before);
        if changed {
            hub.emit_bot(&id);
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
