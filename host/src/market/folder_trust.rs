//! The card that asks the user whether a bot's agent may trust a folder it refused for lack of trust (Cursor's
//! "Workspace Trust Required", `codync_agent::trust`): Trust records their consent (`agent::folder_trust`) and sends
//! the messages it holds again, to an agent started with its official trust flag; Not now leaves the folder untrusted
//! and the bot stopped, and the next message asks again. Like the sign-in card (`agent_sign_in`) it has no time limit,
//! sits where the user is (a background thread's in its bot's chat, marked as its task's) and keeps one card per bot,
//! agent, folder and thread, which later messages join.

use super::requests::{RequestKind, RequestStatus};
use crate::{
    LockExt,
    agent::bot::Cmd,
    analytics::{self, Event},
    chat::work::TaskMark,
    hub::Hub,
    store::{Entry, EntryKind, Lane},
};
use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use std::path::Path;

/// Folder trust cards change from bot actors and API calls alike (no `.await` while held).
static CARDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Where the card was asked, for analytics.
#[derive(Clone, Copy)]
pub enum Place {
    Chat,
    Thread,
}

impl Place {
    fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Thread => "thread",
        }
    }
}

/// What the card says, by the agent's name (`Cursor`) and the folder.
fn asking(name: &str, folder: &Path) -> String {
    format!(
        "{name} wants to trust {}. Trusting it lets that folder's .cursor settings (MCP servers, rules) load.",
        folder.display()
    )
}

/// Whether `card` asks to trust a folder.
pub fn is_card(card: &Entry) -> bool {
    let kind = &card.data["connectionRequest"]["kind"];
    serde_json::from_value::<RequestKind>(kind.clone()).is_ok_and(|kind| kind == RequestKind::FolderTrust)
}

/// `bot`'s agent `backend` refused `folder`: a card in `lane` asks whether it may trust it, holding `entries` (the
/// messages it couldn't answer) until the user answers. `task`: a background thread's, in its bot's chat.
pub fn invite(
    hub: &Hub,
    bot: &str,
    lane: &Lane,
    backend: &str,
    folder: &Path,
    entries: &[String],
    task: Option<&TaskMark>,
) -> Result<()> {
    let _guard = CARDS.locked();
    let folder_text = folder.to_string_lossy();
    let mine = |card: &Entry| {
        let request = &card.data["connectionRequest"];
        card.bot_id == lane.chat
            && request["botId"] == bot
            && request["folder"] == folder_text.as_ref()
            && card.data["thread"]["id"].as_str() == task.map(TaskMark::thread)
    };
    if let Some(card) = hub.store.pending_folder_trusts(backend)?.into_iter().find(mine) {
        let mut data = card.data.clone();
        let mut ids = data["connectionRequest"]["entryIds"].as_array().cloned().unwrap_or_default();
        for id in entries {
            if !ids.iter().any(|v| v == id.as_str()) {
                ids.push(json!(id));
            }
        }
        data["connectionRequest"]["entryIds"] = Value::Array(ids);
        if let Some(task) = task {
            task.apply(&mut data);
        }
        if data != card.data {
            hub.set_entry(&card.id, &data).ok_or_else(|| anyhow!("could not update the folder trust card"))?;
        }
        return Ok(());
    }
    let name = codync_agent::backends::harness(backend).map_or(backend, |h| h.name);
    let request = json!({"kind": RequestKind::FolderTrust, "status": RequestStatus::Pending, "title": name,
        "botId": bot, "backend": backend, "folder": folder_text, "entryIds": entries});
    let mut data = json!({"text": asking(name, folder), "connectionRequest": request});
    if let Some(task) = task {
        task.apply(&mut data);
    }
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(bot), &data)
        .ok_or_else(|| anyhow!("could not save the folder trust card"))?;
    let place = if task.is_some() { Place::Thread } else { Place::Chat };
    capture(hub, Event::FolderTrustAsked, backend, place);
    Ok(())
}

/// `answerFolderTrust`: the user's answer to card `id`. Trust records it and completes every card waiting on that
/// agent and folder, whose messages go out again; Not now declines this card, and its bot (or thread) stops with the
/// reason. Gives back the card. The first answer wins: a second one (another client's, at the same moment) finds the
/// card answered and gets it back as the first left it.
pub fn answer(hub: &Hub, id: &str, trust: bool) -> Result<Value> {
    let _guard = CARDS.locked();
    let card = hub.store.entry(id).ok_or_else(|| anyhow!("unknown folder trust card"))?;
    let request = &card.data["connectionRequest"];
    ensure!(is_card(&card), "this isn't a folder trust card");
    let status = serde_json::from_value::<RequestStatus>(request["status"].clone()).ok();
    if status != Some(RequestStatus::Pending) {
        return Ok(json!({"entry": card}));
    }
    let request = &card.data["connectionRequest"];
    let backend = request["backend"].as_str().unwrap_or_default().to_owned();
    let folder = request["folder"].as_str().unwrap_or_default().to_owned();
    ensure!(!backend.is_empty() && !folder.is_empty(), "this folder trust card names no agent or folder");
    let place = if card.data["thread"]["id"].is_string() { Place::Thread } else { Place::Chat };
    if trust {
        crate::agent::folder_trust::trust(&hub.store, &backend, Path::new(&folder))?;
        capture(hub, Event::FolderTrustGranted, &backend, place);
        trusted(hub, &backend, &folder)?;
    } else {
        decline(hub, &card)?;
        capture(hub, Event::FolderTrustDeclined, &backend, place);
    }
    Ok(json!({"entry": hub.store.entry(id)}))
}

/// Agent `backend` may trust `folder` now: its cards complete, and the messages they hold go out again (to an agent
/// started with its trust flag: `Actor::ensure_session`). The caller holds `CARDS`.
fn trusted(hub: &Hub, backend: &str, folder: &str) -> Result<()> {
    for card in hub.store.pending_folder_trusts(backend)? {
        if card.data["connectionRequest"]["folder"] != folder {
            continue;
        }
        let mut data = card.data.clone();
        data["connectionRequest"]["status"] = serde_json::to_value(RequestStatus::Ready)?;
        hub.set_entry(&card.id, &data).ok_or_else(|| anyhow!("could not complete the folder trust card"))?;
        let ids = data["connectionRequest"]["entryIds"].as_array().cloned().unwrap_or_default();
        // One card's messages that can't go out don't keep the next card's from going.
        if let Err(error) = super::agent_sign_in::send_again(hub, ids.iter().filter_map(Value::as_str)) {
            tracing::warn!(card = card.id, error = format!("{error:#}"), "couldn't send held messages again");
        }
    }
    Ok(())
}

/// Not now: the card says so, and the bot it was asked for (a thread's, when it is one) stops with the reason. The
/// caller holds `CARDS`.
fn decline(hub: &Hub, card: &Entry) -> Result<()> {
    let mut data = card.data.clone();
    data["connectionRequest"]["status"] = serde_json::to_value(RequestStatus::Declined)?;
    hub.set_entry(&card.id, &data).ok_or_else(|| anyhow!("could not decline the folder trust card"))?;
    let asked = data["thread"]["id"].as_str().or(data["connectionRequest"]["botId"].as_str()).unwrap_or_default();
    let name = data["connectionRequest"]["title"].as_str().unwrap_or_default().to_owned();
    if let Err(error) = hub.send_cmd(asked, Cmd::FolderNotTrusted { name }) {
        tracing::info!(bot = asked, error = format!("{error:#}"), "couldn't tell the bot its folder isn't trusted");
    }
    Ok(())
}

fn capture(hub: &Hub, event: Event, backend: &str, place: Place) {
    let props =
        serde_json::Map::from_iter([("agent".to_owned(), json!(backend)), ("place".to_owned(), json!(place.as_str()))]);
    analytics::capture(hub, event, props);
}

#[cfg(test)]
mod tests {
    use super::super::requests::tests::fixture;
    use super::*;

    /// Trust and Not now sent at once from two clients: one of them wins, and the card ends as that one left it
    /// (Ready when the consent was saved), never Not trusted over a saved Trust.
    #[tokio::test]
    async fn answers_at_the_same_moment_leave_the_first_ones_result() {
        let (hub, dir) = fixture();
        for round in 0..20 {
            let folder = dir.join(format!("project-{round}"));
            std::fs::create_dir_all(&folder).unwrap();
            invite(&hub, "bot", &Lane::main("bot"), "cursor", &folder, &[], None).unwrap();
            let card = hub.store.pending_folder_trusts("cursor").unwrap().pop().expect("a card");
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let answers: Vec<_> = [true, false]
                .into_iter()
                .map(|trust| {
                    let (hub, id, barrier) = (hub.clone(), card.id.clone(), barrier.clone());
                    std::thread::spawn(move || {
                        barrier.wait();
                        answer(&hub, &id, trust).unwrap()
                    })
                })
                .collect();
            for answered in answers {
                answered.join().unwrap();
            }
            let status = hub.store.entry(&card.id).unwrap().data["connectionRequest"]["status"].clone();
            let consent = crate::agent::folder_trust::trusted(&hub.store, "cursor", &folder);
            let expected = if consent { RequestStatus::Ready } else { RequestStatus::Declined };
            assert_eq!(status, serde_json::to_value(expected).unwrap(), "round {round}: consent {consent}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// A message that fails while the card waits joins those it holds, so one answer sends them all.
    #[tokio::test]
    async fn a_later_message_joins_the_card_once() {
        let (hub, dir) = fixture();
        let holds = |messages: &[&str]| {
            let messages: Vec<String> = messages.iter().map(|&id| id.to_owned()).collect();
            invite(&hub, "bot", &Lane::main("bot"), "cursor", &dir, &messages, None).unwrap();
            let cards = hub.store.pending_folder_trusts("cursor").unwrap();
            cards.iter().map(|card| card.data["connectionRequest"]["entryIds"].clone()).collect::<Vec<_>>()
        };
        assert_eq!(holds(&["first"]), [json!(["first"])]);
        assert_eq!(holds(&["second", "first"]), [json!(["first", "second"])]);
        assert_eq!(holds(&[]), [json!(["first", "second"])], "a turn without a message of the user's");
        hub.shutdown().await;
        std::fs::remove_dir_all(dir).ok();
    }
}
