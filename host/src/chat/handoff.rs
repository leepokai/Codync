//! A rollover's handoff. When the bot's main conversation is due to start over (see `agent::bot::compaction`), a
//! card in its chat shows what the new conversation will carry; the user can edit it, or keep the old conversation,
//! until their next message starts the new one with it. The card is a notice whose `handoff` field holds the draft,
//! so an app that doesn't know it still shows the text.

use crate::hub::Hub;
use crate::prompt::escape;
use crate::store::{BotConfig, Entry, EntryKind, Lane, Store};
use anyhow::{Result, anyhow, bail};
use codync_mem::compaction::{Handoff, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The longest handoff a user can save.
const MAX_CHARS: usize = 20_000;
/// The user's messages a handoff repeats word for word.
const REQUESTS: usize = 4;
/// Main-chat entries read to build one.
const READ: i64 = 120;
/// A card's line once the old conversation goes on.
const KEPT: &str = "Kept this conversation.";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// The next message starts a new conversation with it.
    Draft,
    Sent,
    /// The user kept the old conversation.
    Kept,
}

/// Why the conversation starts over.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// A large conversation whose prompt cache expired: going on would read it all again at full price.
    Cold,
    /// A long absence after several summaries.
    Away,
    /// Summaries stopped freeing room.
    Full,
    /// The conversation reached its protected size (the user's, or the Auto safety net's), and its agent has no
    /// command to summarize it.
    Long,
}

impl Reason {
    fn line(self) -> &'static str {
        match self {
            Self::Cold => {
                "This conversation is long and has gone quiet, so your next message starts a fresh one carrying this summary."
            }
            Self::Away => {
                "You've been away a while and this conversation has been summarized several times, so your next message starts a fresh one carrying this summary."
            }
            Self::Full => {
                "Summarizing this conversation no longer frees enough room, so your next message starts a fresh one carrying this summary."
            }
            Self::Long => {
                "This conversation reached its protected context size and its agent can't summarize it, so your next message starts a fresh one carrying this summary."
            }
        }
    }

    /// An automatic rollover's card: no draft waits for the user's next message.
    fn automatic_line(self) -> &'static str {
        match self {
            Self::Cold => {
                "This conversation is long and has gone quiet, so the next turn starts a fresh one carrying this summary."
            }
            Self::Away => {
                "This conversation has been summarized several times over a long stretch, so the next turn starts a fresh one carrying this summary."
            }
            Self::Full => {
                "This conversation is too full to summarize usefully, so the next turn starts a fresh one carrying this summary."
            }
            Self::Long => {
                "This conversation reached its protected context size and its agent can't summarize it, so the next turn starts a fresh one carrying this summary."
            }
        }
    }
}

fn key(bot: &str) -> String {
    format!("handoff.{bot}")
}

fn automatic_key(bot: &str) -> String {
    format!("handoff.automatic.{bot}")
}

/// An automatic rollover's durable handoff: the session it replaces and what the fresh one carries. `receiving` is
/// the fresh session the handoff was announced to (its prompt is about to be written), settled only once that
/// turn's outcome is known. `written` is narrower: the session the prompt was actually written to. Announced is
/// not written — a crash between the two must carry the handoff again, not skip it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Automatic {
    pub session: String,
    pub text: String,
    #[serde(default)]
    pub receiving: Option<String>,
    /// Records saved before this field existed read as unwritten, so their session carries the recap again
    /// rather than skipping one it may never have heard.
    #[serde(default)]
    pub written: Option<String>,
}

/// Where the harness's last summary of a session is kept.
pub fn summary_key(bot: &str, session: &str) -> String {
    format!("compaction.summary.{bot}.{session}")
}

/// Posts the card for `session`, the bot's main conversation, built from its chat.
pub fn draft(hub: &Hub, cfg: &BotConfig, session: &str, reason: Reason) -> Result<Entry> {
    let text = build(&hub.store, &cfg.id, session)?;
    let lane = Lane::main(&cfg.id);
    let data = json!({
        "text": reason.line(),
        "style": "info",
        "author": cfg.id,
        "handoff": {"status": Status::Draft, "reason": reason, "text": text},
    });
    let entry = hub
        .add_entry(&lane, EntryKind::Notice, hub.store.max_turn(&cfg.id), &data)
        .ok_or_else(|| anyhow!("couldn't post the handoff"))?;
    hub.store.kv_set(&key(&cfg.id), &entry.id)?;
    Ok(entry)
}

/// Builds `session`'s handoff for an automatic rollover, keeps it until a fresh session accepts it, and posts it as
/// a settled card. The text is what the next turn's fresh session carries.
/// `automatic` as of before `before_seq`: the batch whose prompt is still being prepared is not conversation the
/// replaced session ever heard, so it is neither quoted nor bookmarked in its handoff.
pub fn automatic(hub: &Hub, cfg: &BotConfig, session: &str, reason: Reason, before_seq: Option<i64>) -> Result<String> {
    let text = build_before(&hub.store, &cfg.id, session, before_seq)?;
    // The durable record comes first: a restart after the visible card must still carry the handoff exactly once.
    let kept = Automatic { session: session.to_owned(), text: text.clone(), receiving: None, written: None };
    hub.store.kv_set(&automatic_key(&cfg.id), &serde_json::to_string(&kept)?)?;
    let lane = Lane::main(&cfg.id);
    let data = json!({
        "text": reason.automatic_line(),
        "style": "info",
        "author": cfg.id,
        "handoff": {"status": Status::Sent, "reason": reason, "text": text},
    });
    if hub.add_entry(&lane, EntryKind::Notice, hub.store.max_turn(&cfg.id), &data).is_none() {
        tracing::warn!(bot = %cfg.id, "couldn't post the rollover handoff; keeping it for the next turn");
    }
    Ok(text)
}

/// An automatic rollover handoff not yet accepted into a fresh session's prompt.
pub fn automatic_pending(store: &Store, bot: &str) -> Option<Automatic> {
    let stored = store.kv_get(&automatic_key(bot))?;
    serde_json::from_str(&stored).ok().filter(|kept: &Automatic| !kept.text.is_empty())
}

/// The handoff is going out in `session`'s prompt: announced, not yet written. It stays durable until that turn is
/// known to have gone through, so a rejection before the model runs can't lose it.
pub fn automatic_receiving(store: &Store, bot: &str, session: &str) {
    let Some(mut kept) = automatic_pending(store, bot) else { return };
    if kept.receiving.as_deref() == Some(session) {
        return;
    }
    kept.receiving = Some(session.to_owned());
    // A new receiving session has heard nothing yet, whatever an earlier one was written.
    kept.written = None;
    save_automatic(store, bot, &kept);
}

/// The prompt carrying the handoff was written to `session` (`prompt()` returned): the session has heard it,
/// whatever the turn's outcome, and must not carry it again.
pub fn automatic_written(store: &Store, bot: &str, session: &str) {
    let Some(mut kept) = automatic_pending(store, bot) else { return };
    if kept.receiving.as_deref() != Some(session) || kept.written.as_deref() == Some(session) {
        return;
    }
    kept.written = Some(session.to_owned());
    save_automatic(store, bot, &kept);
}

/// The prompt carrying the handoff was rejected before it was written: the retry must carry it again, even in the
/// same session. One that was written keeps its received state however the turn ends — repeating the recap in
/// that session would duplicate it. A restart before either outcome leaves `receiving` in place, so resuming
/// that session doesn't repeat it either; `written` is what tells a resumed unwritten prompt from a written one.
pub fn automatic_rejected(store: &Store, bot: &str, session: &str) {
    let Some(mut kept) = automatic_pending(store, bot) else { return };
    if kept.receiving.as_deref() != Some(session) || kept.written.as_deref() == Some(session) {
        return;
    }
    kept.receiving = None;
    save_automatic(store, bot, &kept);
}

fn save_automatic(store: &Store, bot: &str, kept: &Automatic) {
    let stored = match serde_json::to_string(kept) {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!(bot = %bot, error = format!("{error:#}"), "couldn't record the handoff's session");
            return;
        }
    };
    if let Err(error) = store.kv_set(&automatic_key(bot), &stored) {
        tracing::warn!(bot = %bot, error = format!("{error:#}"), "couldn't record the handoff's session");
    }
}

/// The fresh session accepted the automatic handoff's prompt (it was written there): it must not be carried a
/// second time. An announced-but-unwritten prompt settles nothing.
pub fn automatic_sent(store: &Store, bot: &str, session: &str) {
    if automatic_pending(store, bot).is_none_or(|kept| kept.written.as_deref() != Some(session)) {
        return;
    }
    if let Err(error) = store.kv_delete(&automatic_key(bot)) {
        tracing::warn!(bot = %bot, error = format!("{error:#}"), "couldn't settle the automatic handoff");
    }
}

/// The user started over themselves, so no automatic rollover handoff belongs in their new conversation.
pub fn clear_automatic(store: &Store, bot: &str) {
    if let Err(error) = store.kv_delete(&automatic_key(bot)) {
        tracing::warn!(bot = %bot, error = format!("{error:#}"), "couldn't clear the automatic handoff");
    }
}

fn build(store: &Store, bot: &str, session: &str) -> Result<String> {
    build_before(store, bot, session, None)
}

fn build_before(store: &Store, bot: &str, session: &str, before_seq: Option<i64>) -> Result<String> {
    let mut entries = store.history(bot, before_seq.unwrap_or(i64::MAX), READ)?;
    // A `/side` question and its answer are asides (`chat::side`): not requests a new session takes up.
    entries.retain(|e| e.data["side"] != true);
    let user = EntryKind::User.as_str();
    let requests: Vec<(String, String)> = entries
        .iter()
        .filter(|e| e.kind == user)
        .rev()
        .take(REQUESTS)
        .map(|e| (crate::chat::memory::ymd(e.created_at), escape(&crate::chat::calls::words_of(&e.data)).into_owned()))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let requests: Vec<Request> = requests.iter().map(|(date, text)| Request { date, text }).collect();
    let reply = entries.iter().rev().find(|e| e.kind == "agent" && e.data["final"] == true);
    let plan = entries.iter().rev().find(|e| e.kind == "plan").map(|e| plan_text(&e.data));
    let summary = store.kv_get(&summary_key(bot, session)).map(|s| escape(&s).into_owned());
    let reply = reply.and_then(|e| e.data["text"].as_str()).map(escape);
    let plan = plan.map(|p| escape(&p).into_owned());
    let bookmark = entries.iter().rev().find(|e| e.kind == user || (e.kind == "agent" && e.data["final"] == true));
    Ok(Handoff {
        summary: summary.as_deref(),
        requests: &requests,
        reply: reply.as_deref(),
        plan: plan.as_deref(),
        bookmark: bookmark.map(|e| e.id.as_str()),
    }
    .render())
}

pub(crate) fn plan_text(data: &Value) -> String {
    let steps = data["entries"].as_array().into_iter().flatten();
    steps
        .map(|s| {
            format!("- [{}] {}", s["status"].as_str().unwrap_or("pending"), s["content"].as_str().unwrap_or_default())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The draft the next main-chat message starts a new conversation with: its card and text.
pub fn pending(store: &Store, bot: &str) -> Option<(String, String)> {
    let id = store.kv_get(&key(bot)).filter(|id| !id.is_empty())?;
    let entry = store.entry(&id)?;
    let card = &entry.data["handoff"];
    (card["status"] == json!(Status::Draft)).then(|| (id, card["text"].as_str().unwrap_or_default().to_owned()))
}

/// Whether the user kept the old conversation over the current card; forgets the card either way once it's settled.
pub fn kept(store: &Store, bot: &str) -> bool {
    let Some(id) = store.kv_get(&key(bot)).filter(|id| !id.is_empty()) else { return false };
    let status = store.entry(&id).map(|e| e.data["handoff"]["status"].clone());
    let kept = status.as_ref() == Some(&json!(Status::Kept));
    if status.as_ref() != Some(&json!(Status::Draft)) {
        let _ = store.kv_delete(&key(bot));
    }
    kept
}

/// The new conversation started with the card's text.
pub fn sent(hub: &Hub, bot: &str, id: &str) {
    set_status(hub, id, Status::Sent, "Started a fresh conversation with this summary.");
    let _ = hub.store.kv_delete(&key(bot));
}

/// The setting that called for the card changed: the old conversation goes on, without counting as the user turning
/// a fresh one down.
pub fn withdraw(hub: &Hub, bot: &str, id: &str) {
    set_status(hub, id, Status::Kept, KEPT);
    let _ = hub.store.kv_delete(&key(bot));
}

fn set_status(hub: &Hub, id: &str, status: Status, line: &str) -> Option<Entry> {
    let mut data = hub.store.entry(id)?.data;
    data["handoff"]["status"] = json!(status);
    data["text"] = line.into();
    hub.set_entry(id, &data)
}

/// `editHandoff` and `keepConversation`.
pub fn call(hub: &Hub, method: &str, b: &Value) -> Result<Value> {
    let id = b["entryId"].as_str().ok_or_else(|| anyhow!("entryId required"))?;
    let entry = hub.store.entry(id).filter(|e| e.data["handoff"].is_object()).ok_or_else(|| anyhow!("no such card"))?;
    if entry.data["handoff"]["status"] != json!(Status::Draft) {
        bail!("This conversation already moved on.");
    }
    let entry = match method {
        "editHandoff" => {
            let text =
                b["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| anyhow!("text required"))?;
            if text.chars().count() > MAX_CHARS {
                bail!("A handoff can be at most {MAX_CHARS} characters.");
            }
            let mut data = entry.data;
            data["handoff"]["text"] = text.into();
            hub.set_entry(id, &data)
        }
        "keepConversation" => set_status(hub, id, Status::Kept, KEPT),
        _ => bail!("unknown method {method}"),
    };
    Ok(json!({"entry": entry}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::identity::Identity;

    #[test]
    fn a_withdrawn_card_is_not_the_user_keeping_the_conversation() {
        let dir = std::env::temp_dir().join(format!("codync-handoff-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg: BotConfig = serde_json::from_value(json!({"id": "b", "name": "B", "backend": "codex"})).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        store.save_bot(&cfg).unwrap();
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);

        let card = draft(&hub, &cfg, "s1", Reason::Cold).unwrap();
        withdraw(&hub, "b", &card.id);
        assert_eq!(hub.store.entry(&card.id).unwrap().data["handoff"]["status"], json!(Status::Kept));
        assert!(pending(&hub.store, "b").is_none());
        assert!(!kept(&hub.store, "b"), "the setting took it back, not the user");

        let card = draft(&hub, &cfg, "s1", Reason::Cold).unwrap();
        call(&hub, "keepConversation", &json!({"entryId": card.id})).unwrap();
        assert!(kept(&hub.store, "b"));
        drop(hub);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_automatic_handoff_waits_in_the_store_until_the_prompt_takes_it() {
        let dir = std::env::temp_dir().join(format!("codync-handoff-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg: BotConfig = serde_json::from_value(json!({"id": "b", "name": "B", "backend": "codex"})).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        store.save_bot(&cfg).unwrap();
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);
        let lane = Lane::main("b");
        hub.store.insert_entry(&lane, EntryKind::User, 1, &json!({"text": "finish the migration"})).unwrap();

        let text = automatic(&hub, &cfg, "s1", Reason::Full, None).unwrap();
        assert_eq!(
            automatic_pending(&hub.store, "b").map(|kept| kept.text),
            Some(text),
            "a restart reads the same handoff"
        );
        automatic_sent(&hub.store, "b", "s2");
        assert!(automatic_pending(&hub.store, "b").is_some(), "not sent anywhere yet, a rejection can't lose it");
        automatic_receiving(&hub.store, "b", "s2");
        automatic_sent(&hub.store, "b", "s3");
        assert!(automatic_pending(&hub.store, "b").is_some(), "only the receiving session settles it");
        automatic_rejected(&hub.store, "b", "s3");
        assert_eq!(
            automatic_pending(&hub.store, "b").unwrap().receiving.as_deref(),
            Some("s2"),
            "another session's failure is not its rejection"
        );
        automatic_rejected(&hub.store, "b", "s2");
        assert_eq!(automatic_pending(&hub.store, "b").unwrap().receiving, None, "a rejection sends it again");
        automatic_receiving(&hub.store, "b", "s2");
        automatic_sent(&hub.store, "b", "s2");
        assert!(
            automatic_pending(&hub.store, "b").is_some(),
            "announced is not written: a crash here must carry it again, not skip it"
        );
        automatic_written(&hub.store, "b", "s3");
        assert_eq!(
            automatic_pending(&hub.store, "b").unwrap().written,
            None,
            "only the receiving session's write counts"
        );
        automatic_written(&hub.store, "b", "s2");
        automatic_rejected(&hub.store, "b", "s2");
        let kept = automatic_pending(&hub.store, "b").expect("a failed turn after the write keeps it pending");
        assert_eq!(kept.receiving.as_deref(), Some("s2"), "the prompt was accepted: not re-armed");
        assert_eq!(kept.written.as_deref(), Some("s2"));
        automatic_sent(&hub.store, "b", "s3");
        assert!(automatic_pending(&hub.store, "b").is_some(), "only the session it was written to settles it");
        automatic_sent(&hub.store, "b", "s2");
        assert_eq!(automatic_pending(&hub.store, "b"), None, "accepted once, it is not carried again");
        drop(hub);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_side_question_is_no_request_the_next_session_takes_up() {
        let dir = std::env::temp_dir().join(format!("codync-handoff-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let main = Lane::main("b");
        store.insert_entry(&main, EntryKind::User, 1, &json!({"text": "ship the release"})).unwrap();
        store.insert_entry(&main, EntryKind::User, 2, &json!({"text": "/side how far?", "side": true})).unwrap();
        let handoff = build(&store, "b", "s1").unwrap();
        assert!(handoff.contains("ship the release"), "{handoff}");
        assert!(!handoff.contains("how far"), "{handoff}");
        drop(store);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_automatic_handoff_leaves_the_unwritten_turn_out() {
        let dir = std::env::temp_dir().join(format!("codync-handoff-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let main = Lane::main("b");
        store.insert_entry(&main, EntryKind::User, 1, &json!({"text": "first"})).unwrap();
        let pending = store.insert_entry(&main, EntryKind::User, 2, &json!({"text": "again"})).unwrap();
        store.insert_entry(&main, EntryKind::User, 3, &json!({"text": "and once more"})).unwrap();

        let handoff = build_before(&store, "b", "s1", Some(pending.seq)).unwrap();
        assert!(handoff.contains("first"), "{handoff}");
        assert!(!handoff.contains("again"), "the first unwritten message was never in the replaced session: {handoff}");
        assert!(!handoff.contains("once more"), "the rest of its batch wasn't either: {handoff}");
        drop(store);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_automatic_rollover_posts_a_settled_card_and_returns_its_handoff() {
        let dir = std::env::temp_dir().join(format!("codync-handoff-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg: BotConfig = serde_json::from_value(json!({"id": "b", "name": "B", "backend": "custom"})).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        store.save_bot(&cfg).unwrap();
        store.insert_entry(&Lane::main("b"), EntryKind::User, 1, &json!({"text": "finish the migration"})).unwrap();
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);

        let handoff = automatic(&hub, &cfg, "s1", Reason::Full, None).unwrap();
        assert!(handoff.contains("finish the migration"), "{handoff}");
        let entries = hub.store.history("b", i64::MAX, 10).unwrap();
        let card = entries.iter().find(|e| e.data["handoff"].is_object()).unwrap();
        assert_eq!(card.data["handoff"]["status"], json!(Status::Sent), "nothing waits for the user's review");
        assert_eq!(card.data["handoff"]["text"], json!(handoff));
        assert!(pending(&hub.store, "b").is_none(), "the rollover doesn't wait as a draft");
        drop(hub);
        std::fs::remove_dir_all(dir).ok();
    }
}
