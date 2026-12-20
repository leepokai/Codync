//! The Context overlay: occupancy, last turn's cache, and the folds the host builds when the sheet opens.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::{After, App, Overlay};
use crate::tui::manage::Fetched;

/// What a chat or a thread is carrying, loaded when `/codync-context` opens.
pub struct ContextSheet {
    pub bot: String,
    /// The thread whose session this is; none for the bot's own chat.
    pub thread: Option<String>,
    pub fetched: Fetched,
    pub insight: Value,
    pub scroll: usize,
}

impl ContextSheet {
    fn new(bot: String, thread: Option<String>) -> Self {
        Self { bot, thread, fetched: Fetched::Loading, insight: Value::Null, scroll: 0 }
    }
}

impl App {
    /// Opens the Context overlay for `bot`'s chat, or for `thread` of that bot.
    pub(in crate::tui) fn open_context(&mut self, bot: &str, thread: Option<&str>) {
        if self.bots.get(bot).is_some_and(|b| b.group) {
            return;
        }
        let mut body = json!({"botId": bot, "detail": true});
        if let Some(thread) = thread {
            body["threadId"] = json!(thread);
        }
        self.overlays.push(Overlay::Context(ContextSheet::new(bot.to_owned(), thread.map(str::to_owned))));
        self.call("sessionContext", body, After::SessionContext);
    }

    pub(super) fn context_key(&mut self, mut sheet: ContextSheet, k: KeyEvent) -> Option<Overlay> {
        let (_, height) = crossterm::terminal::size().unwrap_or((80, 24));
        let max = crate::tui::view::context_scroll_max(self, &sheet, height);
        match k.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => None,
            KeyCode::Down | KeyCode::Char('j') => {
                sheet.scroll = (sheet.scroll + 1).min(max);
                Some(Overlay::Context(sheet))
            }
            KeyCode::Up | KeyCode::Char('k') => {
                sheet.scroll = sheet.scroll.saturating_sub(1);
                Some(Overlay::Context(sheet))
            }
            KeyCode::PageDown | KeyCode::Char(' ') => {
                sheet.scroll = (sheet.scroll + 10).min(max);
                Some(Overlay::Context(sheet))
            }
            KeyCode::PageUp => {
                sheet.scroll = sheet.scroll.saturating_sub(10);
                Some(Overlay::Context(sheet))
            }
            KeyCode::Char('r') if matches!(sheet.fetched, Fetched::Failed(_)) => {
                sheet.fetched = Fetched::Loading;
                let mut body = json!({"botId": sheet.bot, "detail": true});
                if let Some(thread) = &sheet.thread {
                    body["threadId"] = json!(thread);
                }
                self.call("sessionContext", body, After::SessionContext);
                Some(Overlay::Context(sheet))
            }
            _ => Some(Overlay::Context(sheet)),
        }
    }

    /// The host's `sessionContext` answer, for the overlay that asked.
    pub(super) fn session_context_answered(&mut self, answer: Result<Value, String>) {
        let Some(Overlay::Context(sheet)) = self.overlays.iter_mut().rev().find(|o| matches!(o, Overlay::Context(_)))
        else {
            return;
        };
        match answer {
            Ok(insight) => {
                sheet.insight = insight;
                sheet.fetched = Fetched::Loaded;
            }
            Err(error) => sheet.fetched = Fetched::Failed(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{After, Msg, Overlay, test_app};
    use super::ContextSheet;
    use crate::tui::app::Bot;
    use crate::tui::manage::Fetched;
    use serde_json::json;

    #[tokio::test]
    async fn opening_context_asks_the_host_and_a_failure_says_so() {
        let mut app = test_app();
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "Bot"})).expect("a bot"));
        app.open_context("b", None);
        assert!(matches!(app.overlays.last(), Some(Overlay::Context(ContextSheet { fetched: Fetched::Loading, .. }))));
        app.on_msg(Msg::Reply(After::SessionContext, Err("unknown method".into())));
        let Some(Overlay::Context(sheet)) = app.overlays.last() else { panic!("the sheet stays") };
        assert!(matches!(&sheet.fetched, Fetched::Failed(e) if e == "unknown method"));
        app.on_msg(Msg::Reply(
            After::SessionContext,
            Ok(json!({"occupancy": {"used": 10, "size": 100}, "cache": "none"})),
        ));
        let Some(Overlay::Context(sheet)) = app.overlays.last() else { panic!("the sheet stays") };
        assert!(matches!(sheet.fetched, Fetched::Loaded));
        assert_eq!(sheet.insight["occupancy"]["used"], 10);
    }

    #[tokio::test]
    async fn a_group_opens_no_context_sheet() {
        let mut app = test_app();
        app.bots.insert("g".into(), Bot::parse(&json!({"id": "g", "kind": "group"})).expect("a group"));
        app.open_context("g", None);
        assert!(app.overlays.is_empty());
    }
}
