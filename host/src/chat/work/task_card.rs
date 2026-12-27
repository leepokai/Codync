//! Which card in its bot's chat a task that needs the user waits on (`work[].card`), so no client works it out from
//! the transcript.

use crate::{agent::bot::NETWORK, market::folder_trust, store::Entry};
use serde::Serialize;

/// The card, and what it asks: one of `agent` (an agent to sign in to), `tool` (Codync's own words, which clients
/// translate: an approval's tool sentence, a domain to reach, a folder to trust) or `title` (the card's own words).
#[derive(Serialize, Debug, PartialEq, Eq)]
pub(super) struct TaskCard {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// Among the `waiting` cards of a bot's chat (oldest first), the one task `id` waits on: the newest that names it or
/// its `thread`, or, when that is a sign-in and another (the agent the turn left signed out, while its fallback was
/// too) holds the task's message, that one, whose sign-in sends it again.
pub(super) fn of(waiting: &[Entry], id: &str, thread: Option<&str>) -> Option<TaskCard> {
    let its =
        |card: &&Entry| card.data["task"] == id || thread.is_some_and(|thread| card.data["thread"]["id"] == thread);
    let sign_in = |card: &Entry| card.data["connectionRequest"].is_object();
    let holds =
        |card: &&Entry| card.data["connectionRequest"]["entryIds"].as_array().is_some_and(|ids| !ids.is_empty());
    let newest = waiting.iter().rfind(its)?;
    let card = if sign_in(newest) { waiting.iter().filter(its).rfind(holds).unwrap_or(newest) } else { newest };
    let text = |v: &serde_json::Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let agent = text(&card.data["connectionRequest"]["title"]);
    if let (Some(agent), true) = (&agent, folder_trust::is_card(card)) {
        let tool = Some(format!("Needs you to trust this folder for {agent}"));
        return Some(TaskCard { id: card.id.clone(), agent: None, tool, title: None });
    }
    let network = || text(&card.data["title"]).filter(|_| card.data[NETWORK].is_object());
    let tool = text(&card.data["tool"]["title"]).or_else(network).filter(|_| agent.is_none());
    let title = (agent.is_none() && tool.is_none())
        .then(|| text(&card.data["title"]).or_else(|| text(&card.data["question"])))
        .flatten();
    Some(TaskCard { id: card.id.clone(), agent, tool, title })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn card(id: &str, data: Value) -> Entry {
        Entry {
            seq: 0,
            id: id.into(),
            bot_id: "b".into(),
            rev: 0,
            kind: "notice".into(),
            turn: 0,
            data,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_task_waits_on_its_newest_card_by_task_or_thread() {
        let cards = [
            card("old", json!({"task": "i1", "title": "npm test"})),
            card("by-thread", json!({"thread": {"id": "t1"}, "question": "Which branch?"})),
            card("other", json!({"task": "i2", "tool": {"title": "Run a command"}})),
        ];
        let found = of(&cards, "i1", Some("t1")).expect("a card");
        assert_eq!((found.id.as_str(), found.title.as_deref()), ("by-thread", Some("Which branch?")));
        assert_eq!(of(&cards, "i1", None).map(|c| c.id).as_deref(), Some("old"));
        assert_eq!(of(&cards, "i2", None).and_then(|c| c.tool).as_deref(), Some("Run a command"));
        assert_eq!(of(&cards, "i9", None), None);
    }

    #[test]
    fn codyncs_own_question_comes_as_words_the_apps_translate() {
        let trust = json!({"kind": "folderTrust", "title": "Cursor", "folder": "/code/app", "entryIds": ["m"]});
        let cards = [
            card("network", json!({"task": "i1", "title": "Connect to npmjs.org", "network": {"host": "npmjs.org"}})),
            card("trust", json!({"task": "i2", "connectionRequest": trust})),
        ];
        let network = of(&cards, "i1", None).expect("a card");
        assert_eq!((network.tool.as_deref(), network.title), (Some("Connect to npmjs.org"), None));
        let trust = of(&cards, "i2", None).expect("a card");
        assert_eq!((trust.tool.as_deref(), trust.agent), (Some("Needs you to trust this folder for Cursor"), None));
    }

    #[test]
    fn the_sign_in_that_holds_the_message_wins_over_a_newer_one() {
        let sign_in = |id: &str, agent: &str, held: Value| {
            card(id, json!({"task": "i", "connectionRequest": {"title": agent, "entryIds": held}}))
        };
        let cards = [sign_in("kimi", "Kimi Code", json!(["m"])), sign_in("codex", "Codex", json!([]))];
        let found = of(&cards, "i", None).expect("a card");
        assert_eq!((found.id.as_str(), found.agent.as_deref()), ("kimi", Some("Kimi Code")));
        let approval = [cards.into_iter().next().expect("one"), card("approval", json!({"task": "i", "title": "ls"}))];
        assert_eq!(of(&approval, "i", None).map(|c| c.id).as_deref(), Some("approval"));
    }
}
