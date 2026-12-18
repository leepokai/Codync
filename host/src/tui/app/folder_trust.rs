//! A folder trust card in the chat (`market::folder_trust`: Cursor refused a folder it doesn't trust): while one is
//! open in the selected chat, `y` trusts the folder and `n` says Not now, answered at once with `answerFolderTrust`.
//! The host does the rest (the consent, starting the agent again with its trust flag, the held messages).

use serde_json::json;

use super::{After, App, Entry};

impl Entry {
    /// A folder trust card still waiting for the user's answer.
    pub(in crate::tui) fn folder_trust_open(&self) -> bool {
        let request = &self.data["connectionRequest"];
        request["kind"] == "folderTrust" && request["status"] == "pending"
    }
}

impl App {
    /// The selected chat's newest open folder trust card, which `y` / `n` answer.
    pub(in crate::tui) fn open_folder_trust(&self) -> Option<&Entry> {
        let bot = self.bot()?;
        self.lane(&bot.id).into_iter().filter(|e| e.folder_trust_open()).max_by_key(|e| e.seq)
    }

    /// `y` / `n` on the open card: trusts the folder or not.
    pub(super) fn answer_folder_trust(&mut self, trust: bool) {
        let Some(id) = self.open_folder_trust().map(|e| e.id.clone()) else { return };
        self.call("answerFolderTrust", json!({"entryId": id, "trust": trust}), After::Nothing);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bot, next_request, recording_host};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::Value;

    fn card(seq: i64, status: &str) -> Entry {
        let request = json!({"kind": "folderTrust", "status": status, "title": "Cursor", "botId": "b",
            "backend": "cursor", "folder": "/code/app", "entryIds": ["m1"]});
        let data = json!({"text": "Cursor wants to trust /code/app.", "connectionRequest": request});
        let id = format!("c{seq}");
        Entry::parse(&json!({"id": id, "botId": "b", "seq": seq, "kind": "notice", "data": data})).expect("an entry").1
    }

    #[tokio::test]
    async fn y_trusts_the_newest_open_card() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new(&base, Some("token")), tx, String::new());
        let bot: Value = json!({"id": "b", "name": "B", "backend": "cursor"});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.selected = Some("b".into());
        app.chat_page = true;
        let lane = app.entries.entry("b".into()).or_default();
        for e in [card(1, "declined"), card(2, "pending")] {
            lane.insert(e.seq, e);
        }
        assert_eq!(app.open_folder_trust().map(|e| e.id.as_str()), Some("c2"), "the declined one is answered");
        app.on_key(KeyEvent::from(KeyCode::Char('y')));
        let request = loop {
            let request = next_request(&mut requests).await;
            if request.starts_with("POST /api/answerFolderTrust") {
                break request;
            }
        };
        assert!(request.ends_with(r#"{"entryId":"c2","trust":true}"#), "{request}");
    }
}
