//! Rewind and double Esc in the terminal, as in the apps: `z` on one of the user's picked messages asks to take the chat
//! back to it (Enter: the chat; `f`: the bot's folder too), and its text comes back to the message box; Esc twice
//! within [`DOUBLE_ESC`] stops the running turn, a single Esc keeping its own meaning.

use super::{After, App, Confirm, ConfirmAct, Kind, Overlay, Status};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How close two presses of Esc come to stop the running turn.
pub(super) const DOUBLE_ESC: Duration = Duration::from_millis(500);

impl App {
    /// An Esc outside every overlay: the second one within [`DOUBLE_ESC`] stops the selected bot's running turn
    /// (`stop`, as `s` does) and is used up; any other goes on to its own meaning.
    pub(super) fn double_esc(&mut self, now: Instant) -> bool {
        let second = self.esc_at.take().is_some_and(|at| now.duration_since(at) <= DOUBLE_ESC);
        let working =
            self.bot().filter(|b| matches!(b.status, Status::Working | Status::NeedsYou)).map(|b| b.id.clone());
        if second && let Some(id) = working {
            self.call("stop", json!({"botId": id, "via": "doubleEsc"}), After::Nothing);
            self.flash("Stopping…");
            return true;
        }
        self.esc_at = Some(now);
        false
    }

    /// `z` on a picked message: one of the user's own asks to rewind the chat to it.
    pub(super) fn ask_rewind(&mut self, bot: &str, entry: &super::Entry) {
        if entry.kind != Kind::User || entry.data["from"] == "host" || entry.data["removed"] == true {
            self.flash("Only your own messages can be rewound to");
            return;
        }
        self.overlays.push(Overlay::Confirm(Confirm {
            title: "Rewind to this message?".into(),
            detail: "It and everything after it leave the chat, and its text comes back to your message box. Messages \
                     to other bots, tasks, routines and files made since stay."
                .into(),
            note: "↵ the chat · f the chat and the bot's folder · esc cancel".into(),
            button: "Rewind",
            act: ConfirmAct::Rewind { bot: bot.to_owned(), entry: entry.id.clone() },
        }));
    }

    /// The confirmed rewind, with the bot's folder when `folder`.
    pub(super) fn rewind(&mut self, bot: &str, entry: &str, folder: bool) {
        self.pick = None;
        self.call("rewind", json!({"botId": bot, "entryId": entry, "folder": folder}), After::Rewound(bot.to_owned()));
        self.flash("Rewinding…");
    }

    /// The host rewound `bot`'s chat: the message's text goes back to its box, and what became of the folder says so.
    pub(super) fn rewound(&mut self, bot: &str, v: &Value) {
        let text = v["text"].as_str().unwrap_or_default();
        self.drafts.insert(bot.to_owned(), super::editor::Editor::with(text));
        if self.selected.as_deref() == Some(bot) {
            self.start_typing();
        }
        self.flash(match v["folder"].as_str() {
            Some("restored") => "Rewound the chat and the bot's folder",
            Some("unavailable") => "Rewound the chat; the folder has no version from then",
            Some("failed") => "Rewound the chat; the folder couldn't go back",
            _ => "Rewound",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Msg, test_app};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};

    fn chat(status: &str) -> App {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "status": status}})));
        app.selected = Some("a".into());
        app
    }

    #[tokio::test]
    async fn esc_twice_quickly_stops_a_running_turn_and_once_does_not() {
        let mut app = chat("working");
        let now = Instant::now();
        assert!(!app.double_esc(now), "the first Esc keeps its meaning");
        assert!(!app.double_esc(now + DOUBLE_ESC * 2), "too slow: a new first press");
        assert!(app.double_esc(now + DOUBLE_ESC * 2 + Duration::from_millis(200)));
        let mut idle = chat("idle");
        assert!(!idle.double_esc(now) && !idle.double_esc(now), "nothing runs: Esc only closes things");
    }

    #[test]
    fn z_on_a_users_message_asks_and_its_text_comes_back_to_the_box() {
        let mut app = chat("idle");
        let e = json!({"id": "m1", "botId": "a", "seq": 1, "kind": "user", "turn": 1, "data": {"text": "first"}});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": e})));
        app.focus = super::super::Focus::Chat;
        app.pick = Some("m1".into());
        app.on_key(KeyEvent::from(KeyCode::Char('z')));
        let asked = matches!(app.overlays.last(), Some(Overlay::Confirm(c))
            if matches!(&c.act, ConfirmAct::Rewind { entry, .. } if entry == "m1"));
        assert!(asked);
        app.rewound("a", &json!({"text": "first", "folder": "kept"}));
        assert_eq!(app.drafts["a"].text, "first");
    }
}
