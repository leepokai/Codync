//! Rewind in the terminal, as in the apps: `z` on one of the user's picked messages in a bot's own chat asks to take
//! the chat back to it (Enter: the chat; `f`: the bot's folder too), and its text comes back to the message box.

use super::{After, App, Confirm, ConfirmAct, Kind, Overlay};
use serde_json::{Value, json};

/// The first host that rewinds.
const REWIND_SINCE: &str = "2.57.2";

impl App {
    /// `z` on a picked message: one of the user's own asks to rewind the chat to it.
    pub(super) fn ask_rewind(&mut self, bot: &str, entry: &super::Entry) {
        if !crate::compat::at_least(&self.host_version, REWIND_SINCE) {
            self.flash(&format!("Rewinding needs Codync {REWIND_SINCE} on the computer"));
            return;
        }
        if self.bot().is_some_and(|b| b.group) {
            self.flash("A group chat can't be rewound");
            return;
        }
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

    /// The host rewound `bot`'s chat: the message's text goes back to its box (an unsent draft there stays, after
    /// it), and what became of the folder says so.
    pub(super) fn rewound(&mut self, bot: &str, v: &Value) {
        let text = v["text"].as_str().unwrap_or_default();
        let draft = self.drafts.get(bot).map(|d| d.text.trim()).filter(|d| !d.is_empty());
        let text = draft.map_or_else(|| text.to_owned(), |draft| [text, draft].join("\n\n"));
        self.drafts.insert(bot.to_owned(), super::editor::Editor::with(&text));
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

    #[test]
    fn z_on_a_users_message_asks_and_its_text_comes_back_to_the_box() {
        let mut app = chat("idle");
        app.host_version = REWIND_SINCE.into();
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
        app.rewound("a", &json!({"text": "again", "folder": "kept"}));
        assert_eq!(app.drafts["a"].text, "again\n\nfirst", "an unsent draft stays");
    }

    #[test]
    fn an_older_host_is_not_asked() {
        let mut app = chat("idle");
        app.host_version = "2.57.1".into();
        let e = json!({"id": "m1", "botId": "a", "seq": 1, "kind": "user", "turn": 1, "data": {"text": "first"}});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": e})));
        app.focus = super::super::Focus::Chat;
        app.pick = Some("m1".into());
        app.on_key(KeyEvent::from(KeyCode::Char('z')));
        assert!(app.overlays.is_empty());
    }
}
