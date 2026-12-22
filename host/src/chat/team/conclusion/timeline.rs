//! What a page's messages show of its rounds' conclusions: the cards of a round are on its last message, kept beside
//! it (`Handed::keep`), which keeps its position when more is said later.
use super::{conversation, words, work};
use crate::store::{BotConfig, Entry, EntryKind, Store};
use serde_json::{Value, json};

/// Where the cards on message `entry` of conversation `page` are.
pub(super) fn key(page: &str, entry: &str) -> String {
    format!("conversation.cards.{page}.{entry}")
}

fn destination(store: &Store, id: &str) -> Option<String> {
    let cfg = store.bot(id).ok().flatten().filter(|row| !row.deleted)?.config;
    Some(work::side_name(store, &cfg))
}

/// The same projection for history, reconnect and live updates. Old transcripts have no
/// trustworthy round markers. Show only explicit reports, beside their local author's entry.
pub fn wire(store: &Store, e: &Entry) -> Value {
    let mut v = json!(e);
    if let Some(anchor) = e.data["conclusion"]["anchor"].as_str() {
        v["data"]["conversationAnchor"] = anchor.into();
    }
    // A forwarded message was posted before its display copy. Its immutable row ID links the two.
    if e.kind == EntryKind::User.as_str()
        && e.data["relay"] == true
        && e.data["conversationAnchor"].is_null()
        && let Some(group) = e.data["conversation"]["id"].as_str()
    {
        v["data"]["conversationAnchor"] = format!("exchange:{group}:followup:{}", e.id).into();
    }
    if e.kind == EntryKind::Notice.as_str() && e.data["exchange"].is_string() {
        v["kind"] = EntryKind::Agent.as_str().into();
        v["data"]["final"] = true.into();
    }
    if v["kind"] == "agent"
        && v["data"]["final"] == true
        && e.data["author"].is_string()
        && let Some(text) = v["data"]["text"].as_str()
        && (text.lines().take(7).count() > 6 || text.chars().take(601).count() > 600)
        && conversation::get(store, &e.bot_id).is_some()
    {
        v["data"]["foldable"] = true.into();
    }
    if e.data["hasReports"] == true {
        v["data"]["reports"] = store.kv_get_json::<Value>(&key(&e.bot_id, &e.id)).unwrap_or(Value::Null);
    }
    if e.kind == EntryKind::Agent.as_str()
        && e.data["final"] == true
        && e.data["request"].is_null()
        && let Some(text) = e.data["text"].as_str()
        && text.contains(&crate::prompt::Tag::Conclusion.open())
        && let Some(talk) = conversation::get(store, &e.bot_id)
        && let (answer, Some(report)) = words::split(text)
    {
        v["data"]["text"] = if answer.is_empty() { words::EMPTY.into() } else { answer.into() };
        if let Some(home) = e.data["author"].as_str()
            && local(&talk, home)
            && let Some(name) = destination(store, home)
            && !report.trim().is_empty()
            && e.data["sideReply"] != true
            && e.data["hasReports"] != true
        {
            v["data"]["reports"] =
                json!([{"home":home,"to":name,"text":report,"level":e.data["level"],"through":e.seq}]);
        }
    }
    v
}

fn local(talk: &BotConfig, home: &str) -> bool {
    talk.members.iter().any(|id| id == home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::prompt::Tag;
    use crate::store::Lane;

    #[tokio::test]
    async fn earlier_messages_only_identify_explicit_local_reports() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        let b = bot("b", "Bo", "/tmp");
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).unwrap();
        }
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b)).unwrap();
        let lane = Lane::main(&talk.id);
        let raw = format!("{}done{}", Tag::Conclusion.open(), Tag::Conclusion.close());
        for (author, text) in [("a", raw.as_str()), ("b", "ordinary"), ("unknown", raw.as_str())] {
            hub.add_entry(&lane, EntryKind::Agent, 1, &json!({"final":true,"author":author,"text":text})).unwrap();
        }
        let rows = hub.store.history(&talk.id, i64::MAX, 10).unwrap();
        let local = wire(&hub.store, &rows[0]);
        assert_eq!(local["data"]["text"], words::EMPTY);
        assert_eq!(local["data"]["reports"][0]["to"], "Ada");
        assert_eq!(local["data"]["reports"][0]["text"], "done");
        assert_eq!(wire(&hub.store, &rows[1]), json!(rows[1]));
        let unknown = wire(&hub.store, &rows[2]);
        assert_eq!(unknown["data"]["text"], words::EMPTY);
        assert!(unknown["data"]["reports"].is_null());
    }
}
