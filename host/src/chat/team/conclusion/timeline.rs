//! What a page's messages show of its rounds' conclusions: the cards of a round are on its last message, kept beside
//! it (`Handed::keep`), which keeps its position when more is said later.
use super::{conversation, words, work};
use crate::store::{BotConfig, Entry, EntryKind, Store};
use serde_json::{Value, json};

/// Where the cards on message `entry` of conversation `page` are.
pub(super) fn key(page: &str, entry: &str) -> String {
    format!("conversation.cards.{page}.{entry}")
}

/// The most lines and characters of a text that shows whole.
pub const FOLD_LINES: usize = 6;
pub const FOLD_CHARS: usize = 600;

/// Past either: the clients fold it, a message as well as a conclusion.
fn long(text: &str) -> bool {
    text.lines().nth(FOLD_LINES).is_some() || text.chars().nth(FOLD_CHARS).is_some()
}

/// The conclusions kept on `e`, as the clients draw them: one card a round (`through`), the delivered one first.
fn cards(store: &Store, e: &Entry) -> Vec<Value> {
    let mut cards: Vec<Value> = store.kv_get_json(&key(&e.bot_id, &e.id)).unwrap_or_default();
    cards.sort_by_key(|card| (card["through"].as_i64(), card["delivery"] == "history"));
    for card in &mut cards {
        card["foldable"] = card["text"].as_str().is_some_and(long).into();
        // Named as its conversation names it now, not as it was when the card was made.
        if let Some(name) = card["home"].as_str().and_then(|home| conversation::named_side(store, &e.bot_id, home)) {
            card["to"] = name.into();
        }
    }
    cards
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
        && e.data["fromThread"].is_null()
        && let Some(author) = e.data["author"].as_str().filter(|author| *author != e.bot_id)
    {
        work::thread_reply::sign_saved(store, author, &mut v["data"]);
    }
    if v["data"]["fromThread"].is_object()
        && let Some(author) = e.data["author"].as_str()
        && let Some(talk) = conversation::get(store, &e.bot_id)
    {
        work::peer::hide_title(store, &talk, author, &mut v["data"]["fromThread"]);
    }
    if v["kind"] == "agent"
        && v["data"]["final"] == true
        && e.data["author"].is_string()
        && v["data"]["text"].as_str().is_some_and(long)
        && conversation::get(store, &e.bot_id).is_some()
    {
        v["data"]["foldable"] = true.into();
    }
    if e.data["hasReports"] == true {
        v["data"]["reports"] = cards(store, e).into();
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
            && let Some(name) = conversation::named_side(store, &e.bot_id, home)
            && !report.trim().is_empty()
            && e.data["sideReply"] != true
            && e.data["hasReports"] != true
        {
            v["data"]["reports"] = json!([{
                "home": home, "to": name, "text": report, "level": e.data["level"], "through": e.seq,
                "foldable": long(&report),
            }]);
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

    /// Both sides of this computer concluded one round: one card, the delivered conclusion first however late it was
    /// written, then one kept before cards said more.
    #[tokio::test]
    async fn a_rounds_delivered_conclusion_comes_before_the_one_only_kept() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).unwrap();
        }
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b)).unwrap();
        let answer = json!({"final": true, "text": "answer", "author": "b", "hasReports": true});
        let last = hub.add_entry(&Lane::main(&talk.id), EntryKind::Agent, 1, &answer).unwrap();
        let long = "a line\n".repeat(7);
        let card = |home: &str, from: &str, text: &str, delivery: &str| {
            json!({"home": home, "to": "as it was named then", "delivery": delivery, "from": from, "topic": "Backups",
                "level": "allow", "failed": false, "text": text, "through": last.seq, "round": 1})
        };
        let both = json!([card("b", "Ada", "kept", "history"), card("a", "Bo", &long, "home")]);
        hub.store.kv_set_json(&key(&talk.id, &last.id), &both).unwrap();
        let cards = wire(&hub.store, &last)["data"]["reports"].clone();
        let part = |i: usize| (cards[i]["to"].clone(), cards[i]["from"].clone(), cards[i]["foldable"].clone());
        assert_eq!(part(0), (json!("Ada"), json!("Bo"), json!(true)), "{cards}");
        assert_eq!(part(1), (json!("Bo"), json!("Ada"), json!(false)), "{cards}");

        let old = json!([{"home": "a", "to": "Ada", "delivery": "home", "topic": null, "level": "allow", "text": long,
            "through": last.seq}]);
        hub.store.kv_set_json(&key(&talk.id, &last.id), &old).unwrap();
        let card = wire(&hub.store, &last)["data"]["reports"][0].clone();
        assert_eq!((&card["text"], &card["foldable"]), (&json!(long), &json!(true)), "{card}");
    }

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
        assert_eq!(local["data"]["reports"][0]["foldable"], false);
        assert_eq!(wire(&hub.store, &rows[1]), json!(rows[1]));
        let unknown = wire(&hub.store, &rows[2]);
        assert_eq!(unknown["data"]["text"], words::EMPTY);
        assert!(unknown["data"]["reports"].is_null());
    }
}
