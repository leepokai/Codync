//! Rewind: the user takes a chat back to one of their own messages. That message and everything after it are taken
//! back (marked `removed`, which every client already hides and no bot, model or list reads), the session is let go,
//! and the next message starts a new one told the chat up to that point as its own (`Change::Rewind`): no agent
//! truncates a session over ACP. With `folder`, the bot's own folder goes back to the version it was at when that
//! message's turn started (`versions::restore`). What left the chat (messages to other bots, tasks, routines,
//! artifacts) stays. A running turn is stopped first; the rewind happens once it has ended (`next_in_queue`).

use super::{Actor, Queued};
use crate::agent::{versions, workspace};
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind};
use anyhow::{Result, anyhow, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use tokio::sync::oneshot;

/// A rewind waiting for the running turn to end.
pub(super) struct Pending {
    entry: Entry,
    folder: bool,
    /// A turn was running when the user rewound.
    stopped: bool,
    reply: oneshot::Sender<Result<Value>>,
}

/// What became of the bot's folder (`folder` on the reply and the event).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Folder {
    /// Not asked for.
    Kept,
    Restored,
    /// No version of that point (a turn from before versions, one that worked elsewhere, a save that took too long).
    Unavailable,
    Failed,
}

/// The folder a rewind to `entry` of `cfg`'s chat can bring back, with the version: a bot's own folder (never a
/// thread's, nor a project's), at the version its turn started from.
fn folder_version(hub: &Hub, cfg: &BotConfig, entry: &str) -> Option<(PathBuf, String)> {
    if cfg.is_thread() {
        return None;
    }
    let dir = workspace::own_folder(cfg)?;
    let version = hub.store.kv_get(&versions::at_key(&cfg.id, entry))?;
    Some((dir, version))
}

/// What the rewind dialog offers for `entry` of `bot`'s chat (`rewindPoint`): whether its folder can go back too.
pub fn point(hub: &Hub, bot: &str, entry: &str) -> Result<Value> {
    let row = hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
    Ok(json!({"folder": folder_version(hub, &row.config, entry).is_some()}))
}

/// Why a rewind failed, for analytics (never the text).
fn category(error: &anyhow::Error) -> &'static str {
    let text = error.to_string();
    if text.contains("isn't in this chat") {
        "not_found"
    } else if text.contains("taken back") {
        "removed"
    } else if text.contains("only a message") {
        "not_users"
    } else if text.contains("another rewind") {
        "superseded"
    } else {
        "other"
    }
}

impl Actor {
    /// `Cmd::Rewind`: checks the message, then rewinds, once the running turn (stopped here) has ended.
    pub(super) async fn rewind(&mut self, entry_id: &str, folder: bool, reply: oneshot::Sender<Result<Value>>) {
        let entry = match self.rewind_point(entry_id) {
            Ok(entry) => entry,
            Err(error) => {
                self.rewind_failed(&error);
                let _ = reply.send(Err(error));
                return;
            }
        };
        let stopped = self.turn.is_some();
        let pending = Pending { entry, folder, stopped, reply };
        if let Some(earlier) = self.rewinding.replace(pending) {
            let error = anyhow!("another rewind came after it");
            self.rewind_failed(&error);
            let _ = earlier.reply.send(Err(error));
        }
        if stopped {
            self.cancel_turn().await;
        } else {
            self.finish_rewind().await;
        }
    }

    /// The message a rewind goes back to: one of the user's own in this chat, still in it.
    fn rewind_point(&self, entry_id: &str) -> Result<Entry> {
        let entry = self.hub.store.entry(entry_id);
        let entry = entry
            .filter(|e| e.bot_id == self.cfg.id && e.kind == EntryKind::User.as_str())
            .ok_or_else(|| anyhow!("that message isn't in this chat"))?;
        ensure!(entry.data["removed"] != true, "that message was taken back already");
        ensure!(entry.data["from"] != "host", "only a message of the user's own can be rewound to");
        Ok(entry)
    }

    /// The rewind waiting, once no turn runs.
    pub(super) async fn finish_rewind(&mut self) {
        if self.turn.is_some() {
            return;
        }
        let Some(pending) = self.rewinding.take() else { return };
        let result = self.rewound(&pending.entry, pending.folder).await;
        match &result {
            Ok(done) => {
                let p = json!({
                    "outcome": "rewound",
                    "folder": done["folder"],
                    "removed": done["removed"],
                    "stopped": pending.stopped,
                    "thread": self.cfg.is_thread(),
                    "agent": self.cfg.backend,
                });
                analytics::capture(&self.hub, Event::ChatRewound, p.as_object().cloned().unwrap_or_default());
            }
            Err(error) => self.rewind_failed(error),
        }
        let _ = pending.reply.send(result);
    }

    fn rewind_failed(&self, error: &anyhow::Error) {
        tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't rewind the chat");
        let p = json!({"outcome": "failed", "reason": category(error), "thread": self.cfg.is_thread()});
        analytics::capture(&self.hub, Event::ChatRewound, p.as_object().cloned().unwrap_or_default());
    }

    /// Takes the chat back to `entry`, lets the session go and owes the next message a recap; with `folder`, brings
    /// the bot's folder back too. The message's text, for the user's message box.
    async fn rewound(&mut self, entry: &Entry, folder: bool) -> Result<Value> {
        // The message may have gone meanwhile (a Stop's cancelled message is still there; an unqueue isn't).
        let entry = self.rewind_point(&entry.id)?;
        let removed = self.hub.rewind_entries(&self.cfg.id, entry.seq)?;
        let gone: HashSet<&str> = removed.iter().map(|e| e.id.as_str()).collect();
        // Messages that waited after it never go out.
        self.queue.retain(|q| !matches!(q, Queued::User { entry_id, .. } if gone.contains(entry_id.as_str())));
        if self.open_card.as_deref().is_some_and(|card| gone.contains(card)) {
            self.open_card = None;
        }
        self.forget_session();
        self.drop_parked();
        self.drop_handoff();
        self.owe_rewind();
        let folder = if folder { self.rewind_folder(&entry).await } else { Folder::Kept };
        self.hub.emit_bot(&self.cfg.id);
        Ok(json!({
            "text": entry.data["text"].as_str().unwrap_or_default(),
            "removed": removed.len(),
            "folder": folder,
        }))
    }

    async fn rewind_folder(&self, entry: &Entry) -> Folder {
        let Some((dir, version)) = folder_version(&self.hub, &self.cfg, &entry.id) else { return Folder::Unavailable };
        let title = entry.data["text"].as_str().unwrap_or_default();
        match versions::restore(&dir, &version, title).await {
            Ok(()) => Folder::Restored,
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't rewind the bot's folder");
                Folder::Failed
            }
        }
    }

    /// The version the bot's folder was at when this turn started (`versions::before`), kept for a rewind to any of
    /// the user's messages the turn answers.
    pub(super) fn note_version(&self, version: &str) {
        if self.cfg.is_thread() {
            return;
        }
        for id in &self.turn_entries {
            if let Err(error) = self.hub.store.kv_set(&versions::at_key(&self.cfg.id, id), version) {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the turn's version");
            }
        }
    }
}
