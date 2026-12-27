//! Explicit, local-only permission requests from the computer access setup flow.

use super::Screen;
#[cfg(target_os = "linux")]
use crate::LockExt;
use anyhow::{Context, Result, bail};
use codync_screen_protocol::{Permission, RequestPermission};
use serde_json::Value;
use std::time::Duration;

/// How long a system dialog waits for a person.
const DIALOG: Duration = Duration::from_mins(2);
/// How long the helper may take to start.
#[cfg(target_os = "linux")]
const START: Duration = Duration::from_secs(10);

impl Screen {
    pub(crate) async fn request_permission(&self, body: &Value) -> Result<Value> {
        let permission: Permission = serde_json::from_value(body["permission"].clone())
            .context("permission must be capture, input or portal")?;
        if cfg!(windows) {
            bail!("Windows does not require these computer access permissions");
        }
        let is_portal = matches!(permission, Permission::Portal);
        if is_portal != cfg!(target_os = "linux") {
            bail!("this permission is not supported on this platform");
        }
        #[cfg(target_os = "linux")]
        self.start_for_setup().await;
        // The dialog waits for a person.
        self.link()?.call_within(&RequestPermission { permission }, DIALOG).await?;
        // Time to turn a bot on next: a desktop that remembers nothing asks again once the helper stopped.
        #[cfg(target_os = "linux")]
        {
            *self.setting_up.locked() = Some(std::time::Instant::now() + DIALOG);
        }
        Ok(self.state())
    }

    /// Runs the helper for someone setting it up, though nothing else needs it yet (Remote screen off, no bot that may
    /// use the computer).
    #[cfg(target_os = "linux")]
    async fn start_for_setup(&self) {
        let now = std::time::Instant::now();
        // The dialog's own time starts once the helper is there.
        *self.setting_up.locked() = Some(now + START + DIALOG);
        while self.link.locked().is_none() && now.elapsed() < START {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn invalid_permission_never_reaches_a_helper() {
        let screen = Screen::new(Some(true), tokio::sync::broadcast::channel(1).0);
        let error = screen.request_permission(&json!({"permission": "all"})).await.unwrap_err();
        assert!(error.to_string().contains("permission must be"));
    }

    #[test]
    fn remote_devices_cannot_request_system_permissions() {
        use crate::api::devices::{Caller, permit};
        assert!(permit(&Caller::Local, "requestScreenPermission").is_ok());
        let device = Caller::Pairing { key: "test".into() };
        assert!(permit(&device, "requestScreenPermission").is_err());
    }
}
