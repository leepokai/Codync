//! `V` in the chat or on a thread's page while a mode the user picked waits for the next turn: the running turn stops and
//! goes on in it now (`applyModeNow`).

use serde_json::json;

use super::{After, App};

impl App {
    /// Bot `bot`'s chat, or with `task` that task's thread, goes on in the mode that waits.
    pub(in crate::tui) fn apply_mode_now(&mut self, bot: &str, task: Option<&str>) {
        let body = match task {
            Some(task) => json!({"botId": bot, "taskId": task}),
            None => json!({"botId": bot}),
        };
        self.call("applyModeNow", body, After::Nothing);
        self.flash("Stop and apply now");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{App, Msg, Overlay, next_request, recording_host};
    use crate::tui::manage::ThreadSheet;
    use crate::tui::net::Client;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::{Value, json};

    /// Bot `b` on Codex with `more`, its chat open.
    async fn chat(more: Value) -> (App, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let (base, requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        app.thread_options = true;
        let mut bot = json!({"id": "b", "name": "B", "backend": "codex", "status": "working"});
        bot.as_object_mut().expect("an object").extend(more.as_object().cloned().expect("an object"));
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot})));
        let codex = json!({"modes": [{"id": "auto", "name": "Auto review"}, {"id": "workspace", "name": "Default"},
            {"id": "read-only", "name": "Read-only"}]});
        app.modes.insert(("codex".into(), None), super::super::parse_modes(&codex));
        app.selected = Some("b".into());
        app.chat_page = true;
        (app, requests)
    }

    /// The body of the next `method` call the host heard.
    async fn body_of(requests: &mut tokio::sync::mpsc::UnboundedReceiver<String>, method: &str) -> String {
        loop {
            let request = next_request(requests).await;
            if request.starts_with(&format!("POST /api/{method} ")) {
                return request.rsplit("\r\n").next().unwrap_or_default().to_owned();
            }
        }
    }

    #[tokio::test]
    async fn the_chat_says_which_mode_waits_and_v_applies_it_now() {
        let waits =
            json!({"runningMode": "workspace", "mode": "auto", "modeWaits": {"name": "Default", "next": "auto"}});
        let (mut app, mut requests) = chat(waits).await;
        let bot = app.bots["b"].clone();
        let shown = |mode: &str| app.turn_mode_shown(Some("b"), "codex", None, Some(mode), bot.mode_waits.as_ref());
        assert_eq!(shown("workspace"), "Default · Auto review applies from the next turn");
        assert_eq!(shown("custom"), "Default · Auto review applies from the next turn", "by the agent's own name");
        app.on_key(KeyEvent::from(KeyCode::Char('V')));
        assert_eq!(body_of(&mut requests, "applyModeNow").await, r#"{"botId":"b"}"#);
    }

    #[tokio::test]
    async fn a_threads_page_applies_the_mode_that_waits_and_m_goes_on_from_it() {
        let task = json!({"id": "t", "title": "Fix", "status": "working", "thread": "th", "runsOn": "codex", "talk": true,
            "permissions": {"mode": "workspace", "waits": {"name": "Default", "next": "auto"}}});
        let (mut app, mut requests) = chat(json!({"work": [task]})).await;
        app.overlays.push(Overlay::Thread(ThreadSheet::new("b".into(), "t".into(), "th".into())));
        app.on_key(KeyEvent::from(KeyCode::Char('V')));
        assert_eq!(body_of(&mut requests, "applyModeNow").await, r#"{"botId":"b","taskId":"t"}"#);
        // The mode it still works in is the next one: picked, nothing waits any more.
        app.on_key(KeyEvent::from(KeyCode::Char('m')));
        assert_eq!(
            body_of(&mut requests, "setThreadOptions").await,
            r#"{"botId":"b","taskId":"t","mode":"workspace"}"#
        );
    }
}
