//! Edit on a queued message (`recallQueued`): it leaves the queue and comes back to the user's message box, its files
//! still on the computer for the message they send again: the actor's decision, what it answers and the sweep of files
//! no message went out with.

use super::Actor;
use crate::analytics::{self, Recall};
use crate::hub::Hub;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// A recalled message, for the message box: what the user wrote (never the `/skill`-expanded text the agent gets), its
/// files (`{id, name, size}`: still on the computer, sent again by id), the message it quoted and what was pasted.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recalled {
    pub(super) text: String,
    pub(super) attachments: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) reply_to: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) pasted: Option<Value>,
}

impl Recalled {
    /// Several messages back in one box, oldest first: their words one after another, every file and pasted text,
    /// and the first one's quote.
    pub fn merged<'a>(messages: impl IntoIterator<Item = &'a Value>) -> Self {
        let mut all = messages.into_iter().map(Self::of);
        let mut first = all.next().unwrap_or_else(|| Self::of(&Value::Null));
        for next in all {
            if !next.text.trim().is_empty() {
                first.text =
                    if first.text.trim().is_empty() { next.text } else { format!("{}\n\n{}", first.text, next.text) };
            }
            if let (Some(files), Some(more)) = (first.attachments.as_array_mut(), next.attachments.as_array()) {
                files.extend(more.iter().cloned());
            }
            if let Some(more) = next.pasted.as_ref().and_then(Value::as_array) {
                let pasted = first.pasted.get_or_insert_with(|| json!([]));
                if let Some(p) = pasted.as_array_mut() {
                    p.extend(more.iter().cloned());
                }
            }
        }
        first
    }

    /// What the saved message `data` brings back.
    fn of(data: &Value) -> Self {
        Self {
            text: data["text"].as_str().unwrap_or_default().to_owned(),
            attachments: if data["attachments"].is_array() { data["attachments"].clone() } else { json!([]) },
            reply_to: data.get("replyTo").cloned().filter(|v| !v.is_null()),
            pasted: data.get("pasted").cloned().filter(|v| !v.is_null()),
        }
    }
}

/// Why a queued message can't come back (`{"refused": …}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RecallRefused {
    /// It went to the agent (its turn came, or it joined the running one).
    Sent,
    /// Send now handed it to the agent, which hasn't said yet whether it takes it.
    Sending,
    /// It isn't there any more (removed, stopped, unknown).
    Gone,
}

impl From<RecallRefused> for Recall {
    fn from(refused: RecallRefused) -> Self {
        match refused {
            RecallRefused::Sent | RecallRefused::Sending => Self::TooLate,
            RecallRefused::Gone => Self::Failed,
        }
    }
}

/// What the user pressed, for analytics: the row's Edit, a menu, or a key (the TUI's `Y`/`E`, ↑ in an empty box).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecallVia {
    #[default]
    Button,
    Menu,
    Key,
}

/// How the user asked, for analytics only.
#[derive(Clone, Copy, Debug, Default)]
pub struct RecallAsk {
    pub via: RecallVia,
    /// The message box already had a draft, which the recalled words go before.
    pub draft_merged: bool,
}

impl Actor {
    /// `recallQueued`: the message comes back to the user's message box instead of going out. Decided here, where
    /// nothing else moves the queue meanwhile. Its files stay for the message the user sends again (`sweep` deletes
    /// those that never went).
    pub(super) fn recall(&mut self, entry_id: &str, ask: RecallAsk) -> Result<Recalled, RecallRefused> {
        let answer = self.recall_now(entry_id);
        let (outcome, files) = match &answer {
            Ok(r) => (Recall::Recalled, r.attachments.as_array().map_or(0, Vec::len)),
            Err(refused) => (Recall::from(*refused), 0),
        };
        analytics::queued_message_recalled(&self.hub, outcome, files, self.cfg.is_thread(), ask);
        answer
    }

    fn recall_now(&mut self, entry_id: &str) -> Result<Recalled, RecallRefused> {
        if self.steers_in_flight.contains_key(entry_id) {
            return Err(RecallRefused::Sending);
        }
        if self.queued_at(entry_id).is_none() {
            let sent = self.hub.store.entry(entry_id).is_some_and(|e| {
                // A message's status is `sent` once it went, or none (an older message).
                e.data["removed"] != true && matches!(e.data["status"].as_str(), None | Some("sent" | "completed"))
            });
            return Err(if sent { RecallRefused::Sent } else { RecallRefused::Gone });
        }
        let data = self.take_out(entry_id, true).ok_or(RecallRefused::Gone)?;
        Ok(Recalled::of(&data))
    }
}

/// How long a recalled message's files wait for the message sent again before they are deleted.
const KEEP_MS: i64 = 24 * 60 * 60 * 1000;

/// Deletes, every hour, the files of messages recalled over a day ago that no message went out with since.
pub(crate) async fn sweep_loop(hub: Arc<Hub>) {
    let mut timer = tokio::time::interval(Duration::from_hours(1));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        let hub = hub.clone();
        if let Err(error) = tokio::task::spawn_blocking(move || sweep(&hub, crate::store::now_ms())).await {
            tracing::warn!(error = format!("{error:#}"), "the recalled files' sweep stopped");
        }
    }
}

/// One sweep at `now`; each message is swept once (its `recalled` mark goes). A file a message recalled since names
/// stays: that message's box may still send it.
pub(crate) fn sweep(hub: &Hub, now: i64) {
    let cutoff = now - KEEP_MS;
    for mut e in hub.store.recalled_before(cutoff) {
        let root = match hub.store.bot(&e.bot_id) {
            Ok(Some(row)) => Some(crate::chat::uploads::root(&row.config)),
            // A deleted bot's files went with it.
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(bot = %e.bot_id, error = format!("{error:#}"), "couldn't read a recalled message's bot");
                continue;
            }
        };
        let files = e.data["attachments"].as_array().into_iter().flatten();
        for id in files.filter_map(|f| f["id"].as_str()) {
            let Some(root) = root.as_deref().filter(|_| !hub.store.upload_in_use(&e.bot_id, id, cutoff)) else {
                continue;
            };
            if let Err(error) = crate::chat::uploads::remove(root, id)
                && root.join(id.to_ascii_lowercase()).exists()
            {
                tracing::warn!(bot = %e.bot_id, error = format!("{error:#}"), "couldn't delete a recalled message's file");
            }
        }
        if let Some(fields) = e.data.as_object_mut() {
            fields.remove("recalled");
        }
        hub.set_entry(&e.id, &e.data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{BotConfig, EntryKind, Lane, Store};

    #[test]
    fn the_sweep_deletes_only_files_no_message_still_needs() {
        let dir = std::env::temp_dir().join(format!("codync-recall-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "h".into(), identity, "t".into(), 0);
        let bot = format!("b{}", uuid::Uuid::new_v4().simple());
        let cfg: BotConfig = serde_json::from_value(json!({"id": bot, "name": "B", "cwd": "/nowhere"})).unwrap();
        hub.store.save_bot(&cfg).unwrap();
        let root = crate::chat::uploads::root(&cfg);
        let [old, resent, recent, again] = std::array::from_fn(|_| uuid::Uuid::new_v4().to_string());
        for id in [&old, &resent, &recent, &again] {
            std::fs::create_dir_all(root.join(id)).unwrap();
        }
        let main = Lane::main(&bot);
        let recalled = |at: i64, files: &[&String]| {
            let files: Vec<_> = files.iter().map(|id| json!({"id": id, "name": "a.png"})).collect();
            let data = json!({"text": "x", "removed": true, "recalled": at, "attachments": files});
            hub.store.insert_entry(&main, EntryKind::User, 1, &data).unwrap().id
        };
        let now = 10 * KEEP_MS;
        let swept = recalled(now - KEEP_MS - 1, &[&old, &resent, &again]);
        let waiting = recalled(now - KEEP_MS + 1, &[&recent]);
        recalled(now - 1, &[&again]);
        let sent = json!({"text": "y", "status": "sent", "attachments": [{"id": resent, "name": "a.png"}]});
        hub.store.insert_entry(&main, EntryKind::User, 2, &sent).unwrap();

        sweep(&hub, now);
        assert!(!root.join(&old).exists(), "a day on, a file no message went out with goes");
        assert!(root.join(&resent).exists(), "the message sent again keeps its file");
        assert!(root.join(&again).exists(), "so does a message recalled again since");
        assert!(root.join(&recent).exists(), "a message recalled within the day keeps its files");
        assert!(hub.store.entry(&swept).unwrap().data["recalled"].is_null(), "swept once");
        assert!(!hub.store.entry(&waiting).unwrap().data["recalled"].is_null());
        std::fs::remove_dir_all(root).ok();
    }
}
