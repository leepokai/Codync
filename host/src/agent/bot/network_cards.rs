//! The cards that ask whether a sandboxed agent may reach a domain its bot's list doesn't have (`sandbox::Proxy` holds
//! the connection meanwhile). They are questions about Codync's own sandbox: only the user answers them, and no
//! approval level does in their place. A card lasts as long as its turn.

use super::{Actor, NoticeStyle};
use crate::sandbox::Answer;
use serde_json::{Value, json};

/// What a network card adds to an approval card, and how clients know one: the domain it is about.
pub(crate) const NETWORK: &str = "network";

impl Actor {
    /// `Cmd::ReachHost`: shows the card about `host`, or refuses it where no turn runs.
    pub(super) fn ask_to_reach(&mut self, host: String) {
        let shown = (self.turn.is_some() && !self.stop_requested)
            .then(|| self.show_card(&format!("Connect to {host}"), card(&self.cfg.name, &host)))
            .flatten();
        match shown {
            Some(id) => {
                self.network_cards.insert(id, host);
            }
            None => self.network.answer(&host, Answer::Deny),
        }
    }

    /// The user's press on network card `id` (none: dismissed, which refuses). Whether it was one.
    pub(super) async fn answer_network(&mut self, id: &str, option: Option<&str>) -> bool {
        let Some(host) = self.network_cards.remove(id) else { return false };
        let answer = option.and_then(Answer::of).unwrap_or(Answer::Deny);
        let listed = answer == Answer::Always && self.list_domain(&host).await;
        self.network.answer(&host, if answer == Answer::Always && !listed { Answer::Conversation } else { answer });
        if let Some(mut card) = self.hub.store.entry(id) {
            card.data["status"] = if option.is_some() { "answered" } else { "cancelled" }.into();
            card.data["selected"] = option.into();
            self.hub.set_entry(id, &card.data);
        }
        crate::analytics::sandbox_network_answered(&self.hub, Some(answer));
        self.continue_when_answered();
        true
    }

    /// Adds `host` to the bot's list; whether it did. One that can't be added still opens for this conversation, and the
    /// chat says so.
    async fn list_domain(&self, host: &str) -> bool {
        let (hub, cfg, domain) = (self.hub.clone(), self.cfg.clone(), host.to_owned());
        let saved = tokio::task::spawn_blocking(move || crate::sandbox::add_domain(&hub, &cfg, &domain)).await;
        if let Err(e) = saved.map_err(anyhow::Error::from).and_then(|saved| saved) {
            tracing::warn!(error = format!("{e:#}"), "couldn't add a domain to a bot's list");
            self.notice(
                &format!("{host} is allowed for this conversation, but couldn't be added to the list: {e:#}"),
                NoticeStyle::Error,
            );
            return false;
        }
        true
    }

    /// The turn is over: its cards expire, and the connections they held are refused.
    pub(super) fn expire_network_cards(&mut self) {
        self.network.turn_ended();
        for id in std::mem::take(&mut self.network_cards).into_keys() {
            if let Some(mut card) = self.hub.store.entry(&id) {
                card.data["status"] = "expired".into();
                self.hub.set_entry(&id, &card.data);
            }
            crate::analytics::sandbox_network_answered(&self.hub, None);
        }
    }
}

/// The card: an approval card, so a client that doesn't know `network` still shows and answers it. The options every
/// client has words for come unnamed.
fn card(bot: &str, host: &str) -> Value {
    json!({
        "title": format!("Connect to {host}"), "toolKind": "fetch", "command": Value::Null, "diffs": [],
        // interface-text-ok: for an app that doesn't know network cards, the others word it themselves
        "detail": format!("{bot} wants to connect to {host}, which isn't on its sandbox's list of domains."),
        NETWORK: {"host": host, "bot": bot},
        "options": [
            {"optionId": Answer::Once, "name": "", "kind": "allow_once"},
            {"optionId": Answer::Conversation, "name": "Allow for this conversation", "kind": "allow_conversation"},
            {"optionId": Answer::Always, "name": "", "kind": "allow_always"},
            {"optionId": Answer::Deny, "name": "", "kind": "reject_once"},
        ],
        "status": "pending", "selected": Value::Null,
    })
}
