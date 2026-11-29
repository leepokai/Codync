//! The account's cloud assistant apps in the network sheet (ChatGPT, Claude, …): each one's address on the account,
//! renamed (a new address, never new access) or forgotten through the host, which changes it for every computer.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::super::app::{App, Editor};
use super::network::{NetReply, NetworkSheet, Step};

/// The longest name an address holds, as the cloud keeps it.
const NAME_LIMIT: usize = 40;

impl NetworkSheet {
    /// The account's cloud assistant apps, as the host last pulled them.
    pub fn cloud_assistants(&self) -> &[Value] {
        self.view.as_ref().and_then(|v| v["cloudAssistants"].as_array()).map_or(&[], Vec::as_slice)
    }

    fn client_at(&self, at: usize) -> Option<String> {
        self.cloud_assistants().get(at).and_then(|a| a["clientId"].as_str()).map(str::to_owned)
    }
}

/// The list: move, or open renaming or forgetting the one picked.
pub(super) fn assistants_key(n: &NetworkSheet, at: usize, k: KeyEvent) -> Step {
    let last = n.cloud_assistants().len().saturating_sub(1);
    match k.code {
        KeyCode::Esc | KeyCode::Char('q') => Step::List,
        KeyCode::Down | KeyCode::Char('j') => Step::Assistants((at + 1).min(last)),
        KeyCode::Up | KeyCode::Char('k') => Step::Assistants(at.saturating_sub(1)),
        KeyCode::Char('n') if n.client_at(at).is_some() => {
            let address = n.cloud_assistants()[at]["address"].as_str().unwrap_or_default();
            Step::RenameAssistant { at, name: Editor::with(address) }
        }
        KeyCode::Char('x') if n.client_at(at).is_some() => Step::ForgetAssistant(at),
        _ => Step::Assistants(at.min(last)),
    }
}

impl App {
    pub(super) fn rename_assistant_key(
        &mut self,
        n: &mut NetworkSheet,
        at: usize,
        mut name: Editor,
        k: KeyEvent,
    ) -> Step {
        match k.code {
            KeyCode::Esc => Step::Assistants(at),
            KeyCode::Enter if !name.text.trim().is_empty() && !n.busy => {
                if let Some(client) = n.client_at(at) {
                    n.busy = true;
                    let body = json!({"clientId": client, "name": name.text.trim()});
                    self.net("renameAssistant", body, NetReply::Done("Assistant renamed"));
                }
                Step::RenameAssistant { at, name }
            }
            _ => {
                name.key(k);
                if name.text.chars().count() > NAME_LIMIT {
                    name = Editor::with(&name.text.chars().take(NAME_LIMIT).collect::<String>());
                }
                Step::RenameAssistant { at, name }
            }
        }
    }

    pub(super) fn forget_assistant_key(&mut self, n: &mut NetworkSheet, at: usize, k: KeyEvent) -> Step {
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => Step::Assistants(at),
            KeyCode::Enter if !n.busy => {
                if let Some(client) = n.client_at(at) {
                    n.busy = true;
                    self.net("forgetAssistant", json!({"clientId": client}), NetReply::Done("Assistant forgotten"));
                }
                Step::ForgetAssistant(at)
            }
            _ => Step::ForgetAssistant(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{Overlay, test_app};
    use super::super::network::tests::{key, owner};
    use super::*;

    #[tokio::test]
    async fn an_assistant_is_renamed_or_forgotten_from_its_list() {
        let mut app = test_app();
        let mut n = owner();
        n.view.as_mut().expect("a view")["cloudAssistants"] = json!([
            {"clientId": "https://chatgpt.com/c.json", "address": "chatgpt", "label": "ChatGPT", "domain": "chatgpt.com"},
            {"clientId": "https://claude.ai/c.json", "address": "claude", "label": "Claude", "domain": "claude.ai"},
        ]);
        let Some(Overlay::Network(n)) = app.network_key(n, key(KeyCode::Char('g'))) else { panic!("kept open") };
        assert!(matches!(n.step, Step::Assistants(0)));
        let Some(Overlay::Network(n)) = app.network_key(n, key(KeyCode::Down)) else { panic!("kept open") };
        let Some(Overlay::Network(n)) = app.network_key(n, key(KeyCode::Char('n'))) else { panic!("kept open") };
        assert!(matches!(&n.step, Step::RenameAssistant { at: 1, name } if name.text == "claude"));
        let Some(Overlay::Network(n)) = app.network_key(n, key(KeyCode::Enter)) else { panic!("kept open") };
        assert!(n.busy, "asked the host");
        let Some(Overlay::Network(mut n)) = app.network_key(n, key(KeyCode::Esc)) else { panic!("kept open") };
        n.busy = false;
        let Some(Overlay::Network(n)) = app.network_key(n, key(KeyCode::Char('x'))) else { panic!("kept open") };
        assert!(matches!(n.step, Step::ForgetAssistant(1)));
        let Some(Overlay::Network(n)) = app.network_key(n, key(KeyCode::Esc)) else { panic!("kept open") };
        let Some(Overlay::Network(n)) = app.network_key(n, key(KeyCode::Esc)) else { panic!("kept open") };
        assert!(matches!(n.step, Step::List));
    }

    #[tokio::test]
    async fn without_assistants_g_does_nothing() {
        let mut app = test_app();
        let Some(Overlay::Network(n)) = app.network_key(owner(), key(KeyCode::Char('g'))) else { panic!("kept open") };
        assert!(matches!(n.step, Step::List));
    }
}
