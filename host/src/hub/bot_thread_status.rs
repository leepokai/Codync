//! *Show bot threads' status*: whether the apps' Threads lists show the status marks of threads a bot started
//! ([notification dots](../../../docs/design/notification-dots.md#show-bot-threads-status)). Off by default; kept here
//! so every device of the account shows the same choice. Bot-started threads never notify, whatever it says.

use super::Hub;
use anyhow::Result;

/// The `kv` key of the switch: "1" when on.
const BOT_THREAD_STATUS: &str = "botThreadStatus";

impl Hub {
    /// Whether the Threads lists show bot-started threads' status marks.
    pub fn bot_thread_status(&self) -> bool {
        self.store.kv_get(BOT_THREAD_STATUS).as_deref() == Some("1")
    }

    /// Apps connected now hear the switch as a `botThreadStatus` event, the others in their next `hello`.
    pub fn set_bot_thread_status(&self, on: bool) -> Result<()> {
        if on { self.store.kv_set(BOT_THREAD_STATUS, "1") } else { self.store.kv_delete(BOT_THREAD_STATUS) }?;
        let _ = self.events.send(serde_json::json!({"type": "botThreadStatus", "enabled": on}));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::Store;

    #[tokio::test]
    async fn the_switch_is_off_until_turned_on_and_every_connected_app_hears_it() {
        let dir = std::env::temp_dir().join(format!("codync-bot-thread-status-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub =
            Hub::new(store, "bot-thread-status".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        assert!(!hub.bot_thread_status(), "off by default");

        let mut events = hub.events.subscribe();
        hub.set_bot_thread_status(true).unwrap();
        assert!(hub.bot_thread_status());
        let heard = std::iter::from_fn(|| events.try_recv().ok()).find(|e| e["type"] == "botThreadStatus");
        assert_eq!(heard, Some(serde_json::json!({"type": "botThreadStatus", "enabled": true})));

        hub.set_bot_thread_status(false).unwrap();
        assert!(!hub.bot_thread_status(), "off again: the key is gone");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
