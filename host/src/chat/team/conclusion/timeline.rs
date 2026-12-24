//! Cards belong to the owner's transcript only. The lane retains an opaque marker, never
//! the private reports. Its last message keeps its position, even after another round starts.
use super::{Conclusion, Said, conversation, pending_key, settled_key, waiting_key, words, work};
use crate::LockExt;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Store};
use serde_json::{Value, json};

fn key(entry: &Entry) -> String {
    format!("conversation.cards.{}.{}", entry.bot_id, entry.id)
}

/// Commit the delivery, watermark and card together, and take away the row the words waited in, so
/// they are in one place or the other whenever the host stops. Updating the same entry for both sides
/// leaves the high-water mark alone. Reactions use this same lock. One handed on ahead ends no exchange: its row stays,
/// saying so, until the thread's work does.
pub(super) fn keep(
    hub: &Hub,
    side: &str,
    home: &str,
    newest: i64,
    conclusion: &Conclusion,
    delivery: super::Delivery,
) -> anyhow::Result<bool> {
    let guard = hub.emit_lock.locked();
    // History is durable but never eligible for a prompt, including during restart.
    let mut set = Vec::new();
    if delivery != super::Delivery::History {
        set.push((pending_key(side, newest), serde_json::to_string(conclusion)?));
    }
    let mut changes = Vec::new();
    if delivery != super::Delivery::Original
        && let Some(mut anchor) = hub.store.exchange_anchor(&conclusion.conversation, newest)?
        && let Some(name) = conversation::named_side(&hub.store, &conclusion.conversation, home)
    {
        let k = key(&anchor);
        let mut cards: Vec<Value> =
            hub.store.kv_read(&k)?.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default();
        cards.retain(|c| c["home"] != home || c["through"] != newest);

        if let Some(title) = &conclusion.topic {
            set.push((format!("conversation.topic.{}", conclusion.conversation), title.clone()));
        }
        let route = if delivery == super::Delivery::History { "history" } else { "home" };
        cards.push(json!({
            "home": home, "to": name, "delivery": route, "from": conclusion.from, "topic": conclusion.topic,
            "level": conclusion.level.word(), "failed": conclusion.failed, "text": conclusion.text, "through": newest,
        }));
        set.push((k, serde_json::to_string(&cards)?));
        anchor.data["hasReports"] = true.into();
        changes.push((anchor.id, anchor.data));
    }
    let ahead = delivery == super::Delivery::Ahead;
    if ahead {
        set.push((waiting_key(side), serde_json::to_string(&Said::handed(newest))?));
    }
    let boundary = super::boundary_key(&conclusion.conversation);
    let Some(updated) = hub.store.save_conclusion(
        &settled_key(side),
        newest,
        (!ahead).then_some(boundary.as_str()),
        &changes,
        &[waiting_key(side)],
        &set,
    )?
    else {
        return Ok(false);
    };
    for e in updated {
        let _ = hub.events.send(crate::hub::entry_event(&hub.store, &e));
    }
    drop(guard);
    if set.iter().any(|(k, _)| k.starts_with("conversation.topic.")) {
        hub.emit_bot(&conclusion.conversation);
    }
    Ok(true)
}

/// The most lines and characters of a text that shows whole.
pub const FOLD_LINES: usize = 6;
pub const FOLD_CHARS: usize = 600;

/// Past either: the clients fold it, a message as well as a conclusion.
fn long(text: &str) -> bool {
    text.lines().nth(FOLD_LINES).is_some() || text.chars().nth(FOLD_CHARS).is_some()
}

/// The conclusions kept on `e`, as the clients draw them: one card an exchange (`through`), the delivered one first.
fn cards(store: &Store, e: &Entry) -> Vec<Value> {
    let mut cards: Vec<Value> = store.kv_get_json(&key(e)).unwrap_or_default();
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
    use super::super::{Ended, read, take, turn_ended};
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::chat::group::chats;
    use crate::prompt::Tag;
    use crate::store::Lane;
    use codync_network::Access;

    #[tokio::test]
    async fn history_cannot_be_requeued_by_repeating_settlement() {
        use super::super::Delivery;

        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        let b = bot("b", "Bo", "/tmp");
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).unwrap();
        }
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b), Access::Allow).unwrap();
        let lane = Lane::main(&talk.id);
        let side = chats::id(&talk.id, "b");
        hub.add_entry(&lane, EntryKind::Agent, 1, &json!({"final":true, "text":"answer", "author":"b"})).unwrap();
        let newest = hub.store.last_seq(&talk.id);
        let report = Conclusion {
            conversation: talk.id.clone(),
            from: "Ada".into(),
            topic: None,
            text: "private history".into(),
            level: crate::access::Level::Ask,
            work: true,
            failed: false,
            hops: 1,
        };
        assert!(keep(&hub, &side, "b", newest, &report, Delivery::History).unwrap());
        assert!(hub.store.kv_get(&pending_key(&side, newest)).is_none());
        assert!(!keep(&hub, &side, "b", newest, &report, Delivery::Home).unwrap());
        assert!(take(&hub, "b").is_none());
        assert_eq!(super::super::covered(&hub.store, &talk.id).unwrap(), newest);
        let anchor = hub.store.history(&talk.id, i64::MAX, 1).unwrap().remove(0);
        assert!(!anchor.data.to_string().contains("private history"));
        let reports = &wire(&hub.store, &anchor)["data"]["reports"];
        assert_eq!(reports.as_array().unwrap().len(), 1);
        assert_eq!(reports[0]["level"], "ask");
        assert_eq!(reports[0]["text"], "private history");
    }

    /// Both sides of this computer concluded one exchange: one card, the delivered conclusion first however late it
    /// was written, then one kept before cards said more.
    #[tokio::test]
    async fn an_exchanges_delivered_conclusion_comes_before_the_one_only_kept() {
        use super::super::Delivery;

        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).unwrap();
        }
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b), Access::Allow).unwrap();
        hub.add_entry(
            &Lane::main(&talk.id),
            EntryKind::Agent,
            1,
            &json!({"final":true, "text":"answer", "author":"b"}),
        );
        let newest = hub.store.last_seq(&talk.id);
        let said = |from: &str, text: &str| Conclusion {
            conversation: talk.id.clone(),
            from: from.into(),
            topic: Some("Backups".into()),
            text: text.into(),
            level: crate::access::Level::Allow,
            work: false,
            failed: false,
            hops: 0,
        };
        let long = "a line\n".repeat(7);
        for (home, from, text, delivery) in
            [("b", "Ada", "kept", Delivery::History), ("a", "Bo", long.as_str(), Delivery::Home)]
        {
            assert!(keep(&hub, &chats::id(&talk.id, home), home, newest, &said(from, text), delivery).unwrap());
        }
        let anchor = hub.store.exchange_anchor(&talk.id, newest).unwrap().unwrap();
        let cards = wire(&hub.store, &anchor)["data"]["reports"].clone();
        let part = |i: usize| (cards[i]["to"].clone(), cards[i]["from"].clone(), cards[i]["foldable"].clone());
        assert_eq!(part(0), (json!("Ada"), json!("Bo"), json!(true)), "{cards}");
        assert_eq!(part(1), (json!("Bo"), json!("Ada"), json!(false)), "{cards}");

        let old = json!([{"home":"a","to":"Ada","delivery":"home","topic":null,"level":"allow","text":long,"through":newest}]);
        hub.store.kv_set_json(&key(&anchor), &old).unwrap();
        let card = wire(&hub.store, &anchor)["data"]["reports"][0].clone();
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
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b), Access::Allow).unwrap();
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

    #[tokio::test]
    async fn both_sides_keep_their_own_report_at_each_round_after_delivery() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        let b = bot("b", "Bo", "/tmp");
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).unwrap();
        }
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b), Access::Allow).unwrap();
        let lane = Lane::main(&talk.id);
        for round in 1..=2 {
            for id in ["a", "b"] {
                let report = format!("report {id} {round}");
                let raw = format!("answer {round}\n{}{report}{}", Tag::Conclusion.open(), Tag::Conclusion.close());
                hub.add_entry(
                    &lane,
                    EntryKind::Agent,
                    round,
                    &json!({"final":true,"author":id,"text":raw,"sideReply":true}),
                )
                .unwrap();
            }
            let newest = hub.store.last_seq(&talk.id);
            for id in ["a", "b"] {
                let raw =
                    format!("answer {round}\n{}report {id} {round}{}", Tag::Conclusion.open(), Tag::Conclusion.close());
                turn_ended(
                    &hub,
                    id,
                    &talk.id,
                    &Ended {
                        topic: None,
                        title: None,
                        explicit: Some(&format!("report {id} {round}")),
                        said: Some(&raw),
                        hops: 0,
                        report: false,
                        failed: false,
                        card_open: false,
                        waiting: &[],
                    },
                );
                let pending = take(&hub, id).unwrap();
                assert!(pending.prompt.contains(&format!("report {id} {round}")));
                read(&hub, id, &pending.keys);
                assert!(take(&hub, id).is_none());
                let duplicate = Conclusion {
                    conversation: talk.id.clone(),
                    from: "other".into(),
                    topic: None,
                    text: "duplicate".into(),
                    level: crate::access::Level::Allow,
                    work: false,
                    failed: false,
                    hops: 0,
                };
                let home = super::super::Delivery::Home;
                assert!(!keep(&hub, &chats::id(&talk.id, id), id, newest, &duplicate, home).unwrap());
                assert!(take(&hub, id).is_none());
                assert_eq!(super::super::covered(&hub.store, &talk.id).unwrap(), newest);
                assert_eq!(hub.store.kv_get(&settled_key(&chats::id(&talk.id, id))), Some(newest.to_string()));
            }
            assert_eq!(hub.store.last_seq(&talk.id), newest);
        }
        let rows = hub.store.history(&talk.id, i64::MAX, 10).unwrap();
        assert_eq!(rows.len(), 4);
        for (index, e) in rows.iter().enumerate() {
            let app = wire(&hub.store, e);
            assert_eq!(app["data"]["text"], format!("answer {}", e.turn));
            assert!(e.data.get("reports").is_none());
            if index % 2 == 0 {
                assert!(app["data"]["reports"].is_null());
                continue;
            }
            let cards = app["data"]["reports"].as_array().unwrap();
            assert_eq!(cards.len(), 2);
            let reacted = crate::api::dispatch(
                &hub,
                &crate::api::devices::Caller::Local,
                "react",
                json!({"entryId":e.id,"emoji":"👍"}),
            )
            .await
            .unwrap();
            let data = &reacted["entry"]["data"];
            assert_eq!(data["text"], app["data"]["text"]);
            assert_eq!(data["reports"], app["data"]["reports"]);
            assert_eq!(data["reactions"], json!(["👍"]));
            for (card, id, name) in [(&cards[0], "a", "Ada"), (&cards[1], "b", "Bo")] {
                assert_eq!(card["to"], name);
                assert_eq!(card["text"], format!("report {id} {}", e.turn));
            }
        }
    }
}
