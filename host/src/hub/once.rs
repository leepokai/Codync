//! A step the host runs at start until it succeeds once (`projects::migrate`, `projects::unstamp_shared_memory`,
//! `project_settings::migrate`).

use super::Hub;
use crate::analytics::{self, Event};
use anyhow::Result;
use serde_json::Map;

/// Runs `run` unless kv `key` says it already succeeded, sending `event` with its count when it changed something. A
/// failure is logged (`couldn't {what}`) and tried again at the next start; the host starts either way.
pub(crate) fn once(hub: &Hub, key: &str, event: Event, what: &str, run: fn(&Hub) -> Result<usize>) {
    if hub.store.kv_get(key).is_some() {
        return;
    }
    match run(hub) {
        Ok(count) => {
            if count > 0 {
                analytics::capture(hub, event, Map::from_iter([("count".to_owned(), count.into())]));
            }
            if let Err(error) = hub.store.kv_set(key, "1") {
                tracing::warn!(error = format!("{error:#}"), key, "couldn't mark a one-time step done");
            }
        }
        Err(error) => tracing::error!(error = format!("{error:#}"), "couldn't {what}"),
    }
}
