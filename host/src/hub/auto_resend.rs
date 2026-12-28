//! *Resend when the limit resets*: when every agent of a chat's or thread's chain rests, its turn waits and goes out
//! again by itself once the first of them recovers (`agent::bot::resend`), rather than failing. On by default; one
//! switch for the computer, kept here so every device of the account shows the same choice.

use super::Hub;
use anyhow::Result;

/// The `kv` key that turns it off: "1" when off, so a computer that never chose has it on.
const AUTO_RESEND_OFF: &str = "autoResendOff";

impl Hub {
    /// Whether a turn every agent rests for waits to go out again when the first one recovers.
    pub fn auto_resend(&self) -> bool {
        !self.switch(AUTO_RESEND_OFF)
    }

    /// Apps connected now hear it as an `autoResend` event, the others in their next `hello`.
    pub fn set_auto_resend(&self, on: bool) -> Result<()> {
        if on { self.store.kv_delete(AUTO_RESEND_OFF) } else { self.store.kv_set(AUTO_RESEND_OFF, "1") }?;
        let _ = self.events.send(serde_json::json!({"type": "autoResend", "enabled": on}));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::Store;

    #[tokio::test]
    async fn the_switch_is_on_until_turned_off_and_every_connected_app_hears_it() {
        let dir = std::env::temp_dir().join(format!("codync-auto-resend-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let hub = Hub::new(
            store,
            "auto-resend".into(),
            Identity::load_or_create(&dir).expect("an identity"),
            "test".into(),
            0,
        );
        assert!(hub.auto_resend(), "on by default");
        let mut events = hub.events.subscribe();
        hub.set_auto_resend(false).expect("saved");
        assert!(!hub.auto_resend());
        let heard = std::iter::from_fn(|| events.try_recv().ok()).find(|e| e["type"] == "autoResend");
        assert_eq!(heard, Some(serde_json::json!({"type": "autoResend", "enabled": false})));
        hub.set_auto_resend(true).expect("saved");
        assert!(hub.auto_resend());
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
