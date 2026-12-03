//! The palette's "Resend when the limit resets": whether a turn every agent of a bot's chain rested for goes out again
//! by itself when the first of them recovers (`setAutoResend`, kept by the host for every app; on by default).

use serde_json::{Value, json};

use super::{After, App};

impl App {
    /// Flips it; nothing before the `hello` says where it stands (or from a host without it).
    pub(super) fn toggle_auto_resend(&mut self) {
        if let Some(on) = self.auto_resend {
            self.call("setAutoResend", json!({"enabled": !on}), After::AutoResend);
        }
    }

    pub(super) fn auto_resend_set(&mut self, v: &Value) {
        self.auto_resend = v["enabled"].as_bool();
        self.flash(if self.auto_resend == Some(true) {
            "Messages resend when the limit resets"
        } else {
            "Messages try the agent that recovers first"
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{App, Msg, next_request, recording_host};
    use crate::tui::net::Client;
    use serde_json::json;

    #[tokio::test]
    async fn the_switch_reads_the_hello_and_the_event_and_flips_it() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        app.toggle_auto_resend();
        assert_eq!(app.auto_resend, None, "nothing to flip before the hello says");
        app.on_msg(Msg::Event(json!({"type": "autoResend", "enabled": true})));
        assert_eq!(app.auto_resend, Some(true));
        app.toggle_auto_resend();
        let request = next_request(&mut requests).await;
        assert!(request.starts_with("POST /api/setAutoResend ") && request.ends_with(r#"{"enabled":false}"#));
        app.auto_resend_set(&json!({"enabled": false}));
        assert_eq!(app.auto_resend, Some(false));
    }
}
