//! A handoff bookmark locates a bounded slice of visible chat, never a saved transcript.
//! Its fingerprint detects changes. Access always comes from the current caller, never the string.
use super::{BotConfig, Entry, Hub, SEARCH_TEXT_CHARS, author, own_chats};
use crate::chat::files::digest_hex;
use crate::store::{EntryKind, Lane, Store};
use anyhow::{Result, ensure};
use codync_agent::acp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) const MAX_MESSAGES: i64 = 120;
pub(super) const PREFIX: &str = "history/";
// interface-text-ok: recovery guidance for the agent reading a historical section
pub(super) const UNAVAILABLE: &str =
    "Handoff section unavailable. Treat the result as unknown. Verify the current state before acting.";

pub(crate) fn fresh_key(bot: &str) -> String {
    format!("fallback.fresh.{bot}")
}

pub(crate) fn boundary(store: &Store, bot: &str) -> Result<i64> {
    read_boundary(store, bot).inspect_err(|error| {
        tracing::warn!(error = format!("{error:#}"), "could not read the handoff reset marker");
    })
}

fn read_boundary(store: &Store, bot: &str) -> Result<i64> {
    let seq = store.kv_read(&fresh_key(bot))?.map(|s| s.parse::<i64>()).transpose()?.unwrap_or(0);
    ensure!(seq >= 0, UNAVAILABLE);
    Ok(seq)
}

pub(crate) fn heard(e: &Entry) -> bool {
    e.kind != EntryKind::User.as_str() || !matches!(e.data["status"].as_str(), Some("queued" | "cancelled" | "failed"))
}

fn eligible(actor: &BotConfig, chat: &str) -> bool {
    !actor.plain && super::super::on(actor) && own_chats(actor).iter().any(|id| id == chat)
}

/// Bind the range to this reader, folder, source and both reset markers, even for a thread reading its home.
pub(crate) fn bookmark(store: &Store, actor: &BotConfig, rows: &[Entry]) -> Option<String> {
    let first = rows.first()?;
    let last = rows.last()?;
    let chat = &first.bot_id;
    if !eligible(actor, chat) || rows.iter().any(|e| e.bot_id != *chat || !heard(e) || !e.is_message()) {
        return None;
    }
    let start = boundary(store, chat).ok()?;
    if first.seq <= start {
        return None;
    }
    let reader = if actor.id == *chat {
        start
    } else {
        let home = store
            .bot(chat)
            .inspect_err(|error| {
                tracing::warn!(error = format!("{error:#}"), "could not verify the handoff source");
            })
            .ok()
            .flatten()?;
        if home.deleted || home.config.is_group() {
            return None;
        }
        boundary(store, &actor.id).ok()?
    };
    let source = if actor.id == *chat { "self" } else { "home" };
    let mut hash = Sha256::new();
    for field in [&actor.id, &actor.cwd, actor.owner(), chat] {
        hash.update(field.as_bytes());
        hash.update([0]);
    }
    hash.update(reader.to_be_bytes());
    hash.update(start.to_be_bytes());
    for entry in rows {
        hash.update(entry.id.as_bytes());
        hash.update(entry.rev.to_be_bytes());
    }
    let stamp = digest_hex(&hash.finalize()[..16]);
    Some(format!("{PREFIX}{source}/{}/{}#{stamp}", first.seq, last.seq))
}

fn message(entry: &Entry) -> Value {
    let text = entry.data["text"].as_str().unwrap_or_default();
    let withheld = codync_mem::check::secrets(text).is_err();
    let excerpt = if withheld { "[withheld]".to_owned() } else { acp::truncate(text, SEARCH_TEXT_CHARS) };
    json!({
        "id":entry.id,"seq":entry.seq,"rev":entry.rev,"time":entry.created_at,"from":author(entry),
        "text":excerpt,"withheld":withheld,"truncated":!withheld && excerpt != text
    })
}

pub(super) fn read(hub: &Hub, actor: &BotConfig, handle: &str, limit: usize) -> Result<Value> {
    let mut parts = handle.trim_start_matches(PREFIX).split('/');
    let chat = match parts.next() {
        Some("self") => &actor.id,
        Some("home") => actor.owner(),
        _ => anyhow::bail!(UNAVAILABLE),
    };
    ensure!(eligible(actor, chat), UNAVAILABLE);
    let first = parts.next().and_then(|s| s.parse::<i64>().ok());
    let last = parts.next().and_then(|s| s.split_once('#')).and_then(|(s, _)| s.parse::<i64>().ok());
    let (Some(first), Some(last)) = (first, last) else { anyhow::bail!(UNAVAILABLE) };
    ensure!(first > 0 && last >= first && parts.next().is_none(), UNAVAILABLE);
    let mut rows = hub.store.messages_through(&Lane::main(chat), first - 1, last, MAX_MESSAGES)?;
    rows.retain(heard);
    ensure!(bookmark(&hub.store, actor, &rows).as_deref() == Some(handle), UNAVAILABLE);
    let split = rows.len().saturating_sub(limit);
    let next = bookmark(&hub.store, actor, &rows[..split]);
    let results: Vec<_> = rows[split..].iter().rev().map(message).collect();
    Ok(json!({"source":handle, "results":results, "next":next}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, folder, hub};
    use crate::chat::memory::tools::search_history;

    fn say(hub: &Hub, chat: &str, text: &str) -> Entry {
        hub.store.insert_entry(&Lane::main(chat), EntryKind::User, 1, &json!({"text":text})).unwrap()
    }

    #[tokio::test]
    async fn a_bookmark_pages_only_the_original_range_and_rechecks_revisions() {
        let hub = hub();
        let actor = bot("a", "A", &folder());
        say(&hub, "a", "before");
        let rows = [say(&hub, "a", "one"), say(&hub, "a", "two"), say(&hub, "a", "three")];
        let key = bookmark(&hub.store, &actor, &rows).unwrap();
        say(&hub, "a", "after");
        let args = json!({"from":key,"limit":2});
        let page = search_history(&hub, &actor, &args).await.unwrap();
        assert_eq!(page["results"][0]["id"], rows[2].id);
        assert_eq!(page["results"][1]["rev"], rows[1].rev);
        let next = search_history(&hub, &actor, &json!({"from":page["next"]})).await.unwrap();
        assert_eq!(next["results"].as_array().unwrap().len(), 1);
        assert_eq!(next["results"][0]["text"], "one");
        assert_eq!(next["next"], Value::Null);
        let empty = json!({"from":key,"query":"  ","where":null,"limit":2});
        assert_eq!(search_history(&hub, &actor, &empty).await.unwrap(), page);
        for mixed in [json!({"from":key,"query":"two"}), json!({"from":key,"where":"here"})] {
            assert!(search_history(&hub, &actor, &mixed).await.is_err());
        }
        hub.store.update_entry(&rows[1].id, &json!({"text":"edited"})).unwrap();
        assert!(search_history(&hub, &actor, &args).await.is_err());
        assert_eq!(super::super::op("search_history", &args), "handoff");
    }

    #[test]
    fn a_home_reference_is_local_to_its_reader_and_expires_on_either_reset() {
        let hub = hub();
        let mut reader = bot("thread-one", "A", &folder());
        reader.thread_of = Some("a".into());
        hub.store.save_bot(&bot("a", "Home", &folder())).unwrap();
        let rows = [say(&hub, "a", "private")];
        let key = bookmark(&hub.store, &reader, &rows).unwrap();
        assert!(read(&hub, &reader, &key, 1).is_ok());
        let mut other = reader.clone();
        other.id = "thread-two".into();
        assert!(read(&hub, &other, &key, 1).is_err());
        other.clone_from(&reader);
        other.cwd.push_str("/moved");
        assert!(read(&hub, &other, &key, 1).is_err());
        other.clone_from(&reader);
        other.plain = true;
        assert!(bookmark(&hub.store, &other, &rows).is_none());
        hub.store.kv_set(&fresh_key(&reader.id), "1").unwrap();
        assert!(read(&hub, &reader, &key, 1).is_err());
        let new = bookmark(&hub.store, &reader, &rows).unwrap();
        hub.store.kv_set(&fresh_key("a"), &rows[0].seq.to_string()).unwrap();
        assert!(read(&hub, &reader, &new, 1).is_err());
        assert!(bookmark(&hub.store, &reader, &rows).is_none());
    }

    #[test]
    fn withdrawn_or_unheard_messages_are_unavailable_and_credentials_are_withheld() {
        let hub = hub();
        let actor = bot("a", "A", &folder());
        let token = format!("ghp_{}", "R8xK2mP9qL4vN7wT3yH6jB1cF5dG0sA2eZ8u");
        let rows = [say(&hub, "a", &token), say(&hub, "a", "withdraw")];
        let key = bookmark(&hub.store, &actor, &rows).unwrap();
        assert_eq!(read(&hub, &actor, &key, 2).unwrap()["results"][1]["text"], "[withheld]");
        hub.store.rewind_entries("a", rows[1].seq, rows[1].turn).unwrap();
        assert!(read(&hub, &actor, &key, 2).is_err());
        let queued = hub.store.insert_entry(&Lane::main("a"), EntryKind::User, 2, &json!({"status":"queued"})).unwrap();
        assert!(bookmark(&hub.store, &actor, &[queued]).is_none());
    }
}
