//! Quote replies: a message the user sends in answer to an earlier one of the same chat (theirs or a bot's).
//! `send` stores the answered message as the new one's `replyTo`; the agent reads it as a note before the text.
//! A bot quotes the same way, with `reply_to` on `send_message` and `send_file` (`chat::outbox`).
//! A reply can answer one part of the message, the text the user selected in it: the quote is then that part.

use crate::hub::Hub;
use crate::store::{EntryKind, Store, message_text};
use anyhow::{Result, anyhow, ensure};
use codync_agent::acp;
use serde_json::{Value, json};

/// How much of the answered message's text the reply keeps.
const QUOTE_BYTES: usize = 500;
/// How much of a selected part it keeps: the user picked it on purpose, so it gets more room than a whole message.
const PART_BYTES: usize = 4000;

/// A conclusion brought back from a side question: it is text, not a message in this chat, so it never hits
/// `store.entry`. It gets the selected-part budget so a long answer survives intact enough for the model.
pub fn side_ask_quote(id: &str, conclusion: &str) -> Result<Value> {
    ensure!(!id.trim().is_empty(), "empty side question quote id");
    let text = conclusion.trim();
    ensure!(!text.is_empty(), "empty side question conclusion");
    Ok(json!({"id": id, "author": "side-ask", "text": acp::truncate(text, PART_BYTES), "sideAsk": true}))
}

/// What `send` stores as `replyTo`: the message answered (`id`, in `chat`), who wrote it (`"user"` or a bot id), its
/// text (or its files' names), and the artifact when it's an artifact card. With `part`, the text the user selected in
/// that message, the quote is that part (`part: true`). The part is taken as sent: it comes from the user's own app, and
/// what they select in the rendered message isn't a substring of its Markdown source.
pub fn quote(store: &Store, chat: &str, id: &str, part: Option<&str>) -> Result<Value> {
    let e = store
        .entry(id)
        .filter(|e| e.bot_id == chat || artifact_card_for(store, e, chat))
        .ok_or_else(|| anyhow!("unknown message"))?;
    let user = e.kind == EntryKind::User.as_str();
    ensure!(e.is_message(), "only messages take replies");
    let author = if user { "user" } else { e.data["author"].as_str().unwrap_or(chat) };
    let mut quote = quote_of(&e.id, author, message_text(&e.data).trim());
    if let Some(artifact) = e.data["artifact"]["id"].as_str() {
        // Quoted under the artifact's current title: the card's text keeps the one it was published with.
        if let Some(current) = crate::chat::artifacts::get(store, author, artifact) {
            quote["text"] = crate::chat::artifacts::card_text(&current.title).into();
        }
        quote["artifact"] = artifact.into();
    } else if let Some(part) = part.map(str::trim).filter(|p| !p.is_empty()) {
        quote["text"] = acp::truncate(part, PART_BYTES).into();
        quote["part"] = true.into();
    }
    Ok(quote)
}

/// Whether `e` is an artifact card that a message in `chat` may be about though it's in another chat: its bot's
/// artifact is the bot's wherever its card went, so its own chat, the groups it is in and a group that holds a card of
/// that artifact (from a member since gone) reply to it from where the user opened it (the viewer's message box).
fn artifact_card_for(store: &Store, e: &crate::store::Entry, chat: &str) -> bool {
    let (Some(artifact), Some(author)) = (e.data["artifact"]["id"].as_str(), e.data["author"].as_str()) else {
        return false;
    };
    author == chat
        || crate::chat::group::chats::has_member(store, chat, author)
        || (crate::chat::group::chats::group(store, chat).is_some() && store.has_artifact_card(chat, artifact))
}

/// A `replyTo` quoting `text` of message `id` by `author`, as long as a quote keeps.
pub fn quote_of(id: &str, author: &str, text: &str) -> Value {
    json!({"id": id, "author": author, "text": acp::truncate(text, QUOTE_BYTES)})
}

/// A bot message's `data` with the message it quotes (`reply_to`, a `quote`), if any, as its `replyTo`.
pub fn with_quote(mut data: Value, quote: Option<Value>) -> Value {
    if let Some(quote) = quote {
        data["replyTo"] = quote;
    }
    data
}

/// The note `me` reads before a reply's text: `[Codync: this replies to your message: "…"]` (`… to this part of your
/// message: "…"]` when the user selected a part), or for its own artifact's
/// card, where that artifact is (`artifacts::note`). Coming from Codync, it stands even when the quoted message is no longer
/// in the agent's session.
pub fn note(hub: &Hub, me: &str, reply: &Value) -> Option<String> {
    if reply["sideAsk"] == true || reply["author"] == "side-ask" {
        let text = reply["text"].as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
        return Some(format!("[Codync: brought back from a side question: \"{text}\"]"));
    }
    if reply["author"] == me
        && let Some(note) =
            reply["artifact"].as_str().and_then(|artifact| crate::chat::artifacts::note(&hub.store, me, artifact))
    {
        return Some(note);
    }
    let text = reply["text"].as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
    let whose = match reply["author"].as_str().unwrap_or_default() {
        "user" => "the user's earlier message".to_owned(),
        author if author == me => "your message".to_owned(),
        author => format!("{}'s message", hub.bot_name(author)),
    };
    let part = if reply["part"] == true { "this part of " } else { "" };
    Some(format!("[Codync: this replies to {part}{whose}: \"{text}\"]"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Lane;

    #[test]
    fn quotes_messages_of_the_same_chat_only() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let chat = Lane::main("b");
        let reply =
            store.insert_entry(&chat, EntryKind::Agent, 1, &json!({"text": "Plan ready", "final": true})).unwrap();
        let narration = store.insert_entry(&chat, EntryKind::Agent, 1, &json!({"text": "reading…"})).unwrap();
        let files = store
            .insert_entry(&chat, EntryKind::User, 2, &json!({"text": "", "attachments": [{"name": "a.png"}]}))
            .unwrap();
        assert_eq!(
            quote(&store, "b", &reply.id, None).unwrap(),
            json!({"id": reply.id, "author": "b", "text": "Plan ready"})
        );
        assert_eq!(
            quote(&store, "b", &files.id, None).unwrap()["text"],
            "a.png",
            "a files-only message quotes its files"
        );
        assert_eq!(quote(&store, "b", &files.id, None).unwrap()["author"], "user");
        assert!(quote(&store, "b", &narration.id, None).is_err(), "the trace isn't in the chat");
        assert!(quote(&store, "other", &reply.id, None).is_err(), "another chat's message");
    }

    #[test]
    fn an_artifact_card_is_quoted_from_any_chat_its_bot_is_in() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let group: crate::store::BotConfig = serde_json::from_value(
            json!({"id": "g", "name": "Crew", "kind": "group", "members": ["b"], "backend": "claude", "cwd": "/tmp"}),
        )
        .unwrap();
        store.save_bot(&group).unwrap();
        let card = json!({"text": "Artifact: Plan", "final": true, "author": "b", "artifact": {"id": "a1"}});
        let in_room = store.insert_entry(&Lane::main("g"), EntryKind::Agent, 1, &card).unwrap();
        let in_chat = store.insert_entry(&Lane::main("b"), EntryKind::Agent, 1, &card).unwrap();
        assert_eq!(
            quote(&store, "b", &in_room.id, None).unwrap()["artifact"],
            "a1",
            "the bot's chat, about its room card"
        );
        assert_eq!(quote(&store, "g", &in_chat.id, None).unwrap()["artifact"], "a1", "its group, about its own chat's");
        assert!(quote(&store, "other", &in_room.id, None).is_err(), "a chat the bot isn't in");
        let left: crate::store::BotConfig = serde_json::from_value(
            json!({"id": "g2", "name": "Old", "kind": "group", "members": [], "backend": "claude", "cwd": "/tmp"}),
        )
        .unwrap();
        store.save_bot(&left).unwrap();
        assert!(quote(&store, "g2", &in_chat.id, None).is_err(), "a group the bot left, without its card");
        store.insert_entry(&Lane::main("g2"), EntryKind::Agent, 1, &card).unwrap();
        assert_eq!(quote(&store, "g2", &in_chat.id, None).unwrap()["artifact"], "a1", "a group holding its older card");
        let reply = json!({"text": "Plan ready", "final": true, "author": "b"});
        let message = store.insert_entry(&Lane::main("g"), EntryKind::Agent, 1, &reply).unwrap();
        assert!(quote(&store, "b", &message.id, None).is_err(), "only artifact cards cross chats");
    }

    #[test]
    fn a_selected_part_replaces_the_whole_message_in_the_quote() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let chat = Lane::main("b");
        let reply = store
            .insert_entry(
                &chat,
                EntryKind::Agent,
                1,
                &json!({"text": "Step one.\n\n**Step two** is risky.", "final": true}),
            )
            .unwrap();
        // The rendered text, without the Markdown markers of the source.
        let part = quote(&store, "b", &reply.id, Some("  Step two is risky. ")).unwrap();
        assert_eq!(part, json!({"id": reply.id, "author": "b", "text": "Step two is risky.", "part": true}));
        assert_eq!(quote(&store, "b", &reply.id, Some("  ")).unwrap()["text"], "Step one.\n\n**Step two** is risky.");
        let long = "x".repeat(PART_BYTES + 100);
        let kept = quote(&store, "b", &reply.id, Some(&long)).unwrap();
        assert!(kept["text"].as_str().unwrap().len() <= PART_BYTES + 4, "a long part is cut");
    }

    #[test]
    fn side_ask_quotes_preserve_conclusion_text_without_store_lookup() {
        let hub = crate::chat::calls::context::tests::hub();
        let quote = side_ask_quote("side-ask:1", "  Use plan B  ").unwrap();
        assert_eq!(quote, json!({"id": "side-ask:1", "author": "side-ask", "text": "Use plan B", "sideAsk": true}));
        assert!(hub.store.entry("side-ask:1").is_none(), "a side conclusion is not a message in the chat");
        let long = "x".repeat(PART_BYTES + 100);
        let kept = side_ask_quote("side-ask:long", &long).unwrap();
        assert!(kept["text"].as_str().unwrap().len() <= PART_BYTES + 4, "a long conclusion is truncated cleanly");
        assert_eq!(
            note(&hub, "b", &quote).as_deref(),
            Some("[Codync: brought back from a side question: \"Use plan B\"]")
        );
        assert!(side_ask_quote("side-ask:empty", "  ").is_err(), "empty conclusions are refused");
        assert!(side_ask_quote("  ", "Use plan B").is_err(), "empty quote ids are refused");
    }
}
