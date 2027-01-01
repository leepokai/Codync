//! An entry as the clients and history hand it out: what its data leaves for the host to say as it is read (names as they
//! are now, what a client folds).
use super::{conversation, work};
use crate::chat::group::across::{reading, writing};
use crate::store::{Entry, EntryKind, Store};
use serde_json::{Value, json};
use std::cell::OnceCell;

/// The most lines and characters of a text that shows whole.
pub const FOLD_LINES: usize = 6;
pub const FOLD_CHARS: usize = 600;

/// Past either: the clients fold it, a message as well as a conclusion.
fn long(text: &str) -> bool {
    text.lines().nth(FOLD_LINES).is_some() || text.chars().nth(FOLD_CHARS).is_some()
}

/// The same for history, a reconnect and live updates.
pub fn wire(store: &Store, e: &Entry) -> Value {
    let mut v = json!(e);
    if let Some(after) = e.data["conversation"]["after"].as_i64() {
        v["seq"] = reading::place(after, e.seq).into();
    }
    if e.data[writing::WAITS_FOR].is_string() {
        v["seq"] = reading::place(e.data[writing::AFTER].as_i64().unwrap_or(reading::LAST), e.seq).into();
    }
    let read = OnceCell::new();
    let page = || read.get_or_init(|| conversation::get(store, &e.bot_id)).as_ref();
    if e.kind == EntryKind::Notice.as_str() && e.data["exchange"].is_string() {
        v["kind"] = EntryKind::Agent.as_str().into();
        v["data"]["final"] = true.into();
    }
    if v["kind"] == "agent"
        && e.data["fromThread"].is_null()
        && let Some(author) = e.data["author"].as_str().filter(|author| *author != e.bot_id)
    {
        work::names::sign_saved(store, author, &mut v["data"]);
    }
    if v["data"]["fromThread"].is_object()
        && let Some(author) = e.data["author"].as_str()
        && let Some(talk) = page()
    {
        work::names::hide_title(store, talk, author, &mut v["data"]["fromThread"]);
    }
    if v["kind"] == "agent"
        && v["data"]["final"] == true
        && e.data["author"].is_string()
        && v["data"]["text"].as_str().is_some_and(long)
        && page().is_some_and(|page| !conversation::is_group(page))
    {
        v["data"]["foldable"] = true.into();
    }
    // Only looked up: on an agent's own question card `request` is a word.
    if let Some(asked) = v.pointer_mut("/data/request/to").and_then(Value::as_array_mut)
        && let Some(page) = page()
    {
        for one in asked {
            let party = one["id"].as_str().and_then(|id| conversation::party(store, page, id));
            if let (Some(one), Some(Value::Object(party))) = (one.as_object_mut(), party) {
                one.extend(party);
            }
        }
    }
    if let Some(text) = e.data["conclusion"]["text"].as_str() {
        v["data"]["conclusion"]["foldable"] = long(text).into();
        // Named as its conversation names it now, not as it was when the conclusion was handed on.
        let home = e.data["conclusion"]["home"].as_str();
        if let Some(name) = home.and_then(|home| conversation::named_side(store, &e.bot_id, home)) {
            v["data"]["conclusion"]["to"] = name.into();
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::Lane;

    #[tokio::test]
    async fn a_conclusion_goes_by_its_homes_name_now_and_folds_when_it_is_long() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/nowhere"), bot("b", "Bo", "/nowhere"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).unwrap();
        }
        let talk = conversation::between(&hub, &a, conversation::Side::Bot(&b)).unwrap();
        for (home, text, name, folds) in [("a", "a line\n".repeat(7), "Ada", true), ("b", "short".into(), "Bo", false)]
        {
            let data = json!({"text": "", "style": "info", "conclusion": {
                "home": home, "to": "as it was named then", "topic": "Backups", "text": text, "level": "allow"}});
            let entry = hub.add_entry(&Lane::main(&talk.id), EntryKind::Notice, 1, &data).unwrap();
            let shown = wire(&hub.store, &entry)["data"]["conclusion"].clone();
            assert_eq!((&shown["to"], &shown["foldable"]), (&json!(name), &json!(folds)), "{shown}");
        }
    }
    /// The key of an agent's own question is under the same name as whom a message asks.
    #[test]
    fn an_entry_that_asks_nobody_goes_out_as_it_is() {
        let hub = hub();
        for data in [json!({"text": "Which?", "request": "q1"}), json!({"text": "Hello"})] {
            let entry = hub.add_entry(&Lane::main("a"), EntryKind::Notice, 1, &data).unwrap();
            assert_eq!(wire(&hub.store, &entry)["data"], data);
        }
    }
}
