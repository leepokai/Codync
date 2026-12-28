//! What the chat and a thread page do about a fallback (`agent::fallback`): `b` switches back to the head of the chain,
//! `F` on a thread the user picked an agent for follows the bot again, and a turn that waits for a usage limit to reset
//! (*Resend when the limit resets*) is cancelled: `s` in the chat, `X` on the thread page.

use serde_json::json;

use super::{After, App, Entry, Kind};

impl App {
    /// `b`: bot `bot`'s chat, or with `task` that task's thread, goes back to the head of its chain (`switchBack`); idle,
    /// it moves now, else with its next turn.
    pub(in crate::tui) fn switch_back(&mut self, bot: &str, task: Option<&str>) {
        let body = match task {
            Some(task) => json!({"botId": bot, "taskId": task}),
            None => json!({"botId": bot}),
        };
        self.call("switchBack", body, After::Nothing);
        self.flash("Switching back…");
    }

    /// `F` on a pinned thread: it drops the agent, login and model picked for it and runs on the bot's again
    /// (`setThreadModel` with `follow`).
    pub(in crate::tui) fn follow_bot(&mut self, bot: &str, task: &str) {
        self.call("setThreadModel", json!({"botId": bot, "taskId": task, "follow": true}), After::Nothing);
        self.flash("Follows the bot");
    }

    /// The notice of chat `chat` whose turn waits for a limit to reset, the newest: what `s` cancels when nothing runs.
    pub(in crate::tui) fn pending_resend(&self, chat: &str) -> Option<&Entry> {
        self.lane(chat).into_iter().filter(|e| resend_pending(e)).max_by_key(|e| e.seq)
    }

    /// `s` in chat `chat` while nothing runs: the waiting turn's messages don't go out again (`cancelResend`); in a
    /// group, the turn of the member whose notice it is. Whether there was one.
    pub(in crate::tui) fn cancel_resend(&mut self, chat: &str) -> bool {
        let Some(bot) = self.pending_resend(chat).map(|e| e.data["author"].as_str().unwrap_or(chat).to_owned()) else {
            return false;
        };
        self.call("cancelResend", json!({"botId": bot}), After::Nothing);
        self.flash("Resend cancelled");
        true
    }

    /// `X` on a thread whose task waits for a limit to reset: it doesn't go out again, and the task ends as stopped.
    pub(in crate::tui) fn cancel_thread_resend(&mut self, bot: &str, task: &str) {
        self.call("cancelResend", json!({"botId": bot, "taskId": task}), After::Nothing);
        self.flash("Resend cancelled");
    }
}

/// A notice whose turn still waits to go out again (`resend.state` `pending`).
pub(in crate::tui) fn resend_pending(e: &Entry) -> bool {
    e.kind == Kind::Notice && e.data["resend"]["state"] == "pending"
}

#[cfg(test)]
mod tests {
    use super::super::{App, Msg, Overlay, next_request, recording_host};
    use crate::tui::manage::ThreadSheet;
    use crate::tui::net::Client;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::json;

    async fn app_on(bot: serde_json::Value) -> (App, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let (base, requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot})));
        app.selected = Some("b".into());
        app.chat_page = true;
        (app, requests)
    }

    fn key(app: &mut App, c: char) {
        app.on_key(KeyEvent::from(KeyCode::Char(c)));
    }

    /// The body of the next `method` call the host heard, past what opening the page asked for.
    async fn body_of(requests: &mut tokio::sync::mpsc::UnboundedReceiver<String>, method: &str) -> String {
        loop {
            let request = next_request(requests).await;
            if request.starts_with(&format!("POST /api/{method} ")) {
                return request.rsplit("\r\n").next().unwrap_or_default().to_owned();
            }
        }
    }

    #[tokio::test]
    async fn b_in_the_chat_switches_back_only_on_a_fallback() {
        let (mut app, mut requests) = app_on(json!({"id": "b", "name": "B", "backend": "claude"})).await;
        key(&mut app, 'b');
        assert!(app.compact, "on its own agent `b` is the compact roster");
        key(&mut app, 'b');
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B", "backend": "claude",
            "agentStep": {"step": 1, "agent": "codex"}}})));
        key(&mut app, 'b');
        assert!(!app.compact);
        assert_eq!(body_of(&mut requests, "switchBack").await, r#"{"botId":"b"}"#);
    }

    #[tokio::test]
    async fn s_cancels_the_newest_waiting_turn_while_nothing_runs() {
        let (mut app, mut requests) = app_on(json!({"id": "b", "name": "B", "backend": "claude"})).await;
        let notice = |seq: i64, state: &str| {
            json!({"type": "entry", "entry": {"id": format!("n{seq}"), "botId": "b", "seq": seq, "kind": "notice",
                "turn": seq, "data": {"text": "No agent could answer", "resend": {"at": 1, "state": state}}}})
        };
        app.on_msg(Msg::Event(notice(1, "cancelled")));
        assert!(app.pending_resend("b").is_none(), "a cancelled one waits no more");
        app.on_msg(Msg::Event(notice(2, "pending")));
        assert_eq!(app.pending_resend("b").map(|e| e.id.as_str()), Some("n2"));
        key(&mut app, 's');
        assert_eq!(body_of(&mut requests, "cancelResend").await, r#"{"botId":"b"}"#);
    }

    #[tokio::test]
    async fn a_thread_page_switches_back_follows_the_bot_and_cancels_its_resend() {
        let task = json!({"id": "t", "title": "Fix", "status": "working", "thread": "th", "pinned": true,
            "fallback": {"step": 1, "agent": "codex", "head": {"agent": "claude"}, "headBack": false}});
        let (mut app, mut requests) =
            app_on(json!({"id": "b", "name": "B", "backend": "claude", "work": [task]})).await;
        app.overlays.push(Overlay::Thread(ThreadSheet::new("b".into(), "t".into(), "th".into())));
        for (c, method, body) in [
            ('b', "switchBack", r#"{"botId":"b","taskId":"t"}"#),
            ('F', "setThreadModel", r#"{"botId":"b","taskId":"t","follow":true}"#),
        ] {
            key(&mut app, c);
            assert_eq!(body_of(&mut requests, method).await, body);
        }
        let waits = json!({"id": "t", "title": "Fix", "status": "waiting", "thread": "th",
            "wait": {"kind": "limitReset", "at": 1}});
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B", "backend": "claude",
            "work": [waits]}})));
        key(&mut app, 'X');
        assert_eq!(body_of(&mut requests, "cancelResend").await, r#"{"botId":"b","taskId":"t"}"#);
    }
}
