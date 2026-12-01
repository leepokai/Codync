//! Account-wide switches kept in `kv` ("1" when on, no key when off) and announced to the apps connected now as
//! `{type: event, enabled}`; the others read them in their next `hello`.

use super::Hub;
use anyhow::Result;

impl Hub {
    /// Whether the switch kept under `key` is on.
    pub(super) fn switch(&self, key: &str) -> bool {
        self.store.kv_get(key).as_deref() == Some("1")
    }

    /// Turns the switch kept under `key` on or off and tells the apps connected now as an `event` event.
    pub(super) fn set_switch(&self, key: &str, event: &str, on: bool) -> Result<()> {
        if on { self.store.kv_set(key, "1") } else { self.store.kv_delete(key) }?;
        let _ = self.events.send(serde_json::json!({"type": event, "enabled": on}));
        Ok(())
    }
}
