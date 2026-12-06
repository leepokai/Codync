//! Rewind: the user takes a chat back to one of their own messages. That message and everything after it are taken
//! back (marked `removed`, which every client already hides and no bot, model or list reads), the session is let go,
//! and the next message starts a new one told the chat up to that point as its own (`Change::Rewind`): no agent
//! truncates a session over ACP. With `folder`, the bot's own folder goes back to the version it was at when that
//! message's turn started (`versions::restore`). What left the chat (messages to other bots, tasks, routines,
//! artifacts) stays. A running turn of this chat is stopped first; the rewind happens once the running turn has ended
//! (`next_in_queue`).

use super::{Actor, Queued};
use crate::agent::{versions, workspace};
use crate::analytics::{self, Event};
use crate::chat::work;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind};
use anyhow::Result;
use serde::Serialize;
use serde_json::json;
use std::collections::HashSet;
use std::path::PathBuf;
use tokio::sync::oneshot;

/// A rewind waiting for the running turn to end.
pub(super) struct Pending {
    entry: Entry,
    folder: bool,
    /// A turn was running when the user rewound.
    stopped: bool,
    reply: oneshot::Sender<Result<Rewound>>,
}

/// A rewind done (`rewind`'s reply).
#[derive(Debug, Serialize)]
pub struct Rewound {
    /// The message's text, for the user's message box.
    text: String,
    /// How many entries were taken back.
    removed: usize,
    folder: Folder,
}

/// Why a rewind was refused; its category goes to analytics, never the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    NotFound,
    Removed,
    NotUsers,
    Superseded,
}

impl Refused {
    fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::Removed => "removed",
            Self::NotUsers => "not_users",
            Self::Superseded => "superseded",
        }
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotFound => "that message isn't in this chat",
            Self::Removed => "that message was taken back already",
            Self::NotUsers => "only a message of the user's own can be rewound to",
            Self::Superseded => "another rewind came after it",
        })
    }
}

impl std::error::Error for Refused {}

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

/// What the rewind dialog offers for `entry` of `cfg`'s chat (`rewindPoint`): whether its folder can go back too.
pub fn point(hub: &Hub, cfg: &BotConfig, entry: &str) -> bool {
    folder_version(hub, cfg, entry).is_some()
}

impl Actor {
    /// `Cmd::Rewind`: checks the message, then rewinds, once the running turn (stopped here) has ended.
    pub(super) async fn rewind(&mut self, entry_id: &str, folder: bool, reply: oneshot::Sender<Result<Rewound>>) {
        let entry = match self.rewind_point(entry_id) {
            Ok(entry) => entry,
            Err(error) => {
                self.rewind_failed(&error);
                let _ = reply.send(Err(error));
                return;
            }
        };
        let running = self.turn.is_some();
        // Only a turn of this chat is stopped: one in a group or a run (workflow, routine) ends on its own first.
        let stopped = running && self.lane.chat == self.cfg.id && self.slot().is_none();
        let pending = Pending { entry, folder, stopped, reply };
        if let Some(earlier) = self.rewinding.replace(pending) {
            let error = Refused::Superseded.into();
            self.rewind_failed(&error);
            let _ = earlier.reply.send(Err(error));
        }
        if stopped {
            self.cancel_turn().await;
        } else if !running {
            self.finish_rewind().await;
        }
    }

    /// The message a rewind goes back to: one of the user's own in this chat, still in it.
    fn rewind_point(&self, entry_id: &str) -> Result<Entry> {
        let entry = self.hub.store.entry(entry_id);
        let entry =
            entry.filter(|e| e.bot_id == self.cfg.id && e.kind == EntryKind::User.as_str()).ok_or(Refused::NotFound)?;
        if entry.data["removed"] == true {
            return Err(Refused::Removed.into());
        }
        if entry.data["from"] == "host" {
            return Err(Refused::NotUsers.into());
        }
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
                    "folder": done.folder,
                    "removed": done.removed,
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
        let reason = error.downcast_ref::<Refused>().map_or("other", |r| r.as_str());
        let p = json!({"outcome": "failed", "reason": reason, "thread": self.cfg.is_thread()});
        analytics::capture(&self.hub, Event::ChatRewound, p.as_object().cloned().unwrap_or_default());
    }

    /// Takes the chat back to `entry`, lets the session go and owes the next message a recap; with `folder`, brings
    /// the bot's folder back too. The message's text, for the user's message box.
    async fn rewound(&mut self, entry: &Entry, folder: bool) -> Result<Rewound> {
        // The message may have gone meanwhile (a Stop's cancelled message is still there; an unqueue isn't).
        let entry = self.rewind_point(&entry.id)?;
        let removed = self.hub.rewind_entries(&self.cfg.id, entry.seq)?;
        let gone: HashSet<&str> = removed.iter().map(|e| e.id.as_str()).collect();
        // Messages that waited after it never go out.
        self.queue.retain(|q| !matches!(q, Queued::User { entry_id, .. } if gone.contains(entry_id.as_str())));
        // Nor do those waiting to go out again once a limit resets.
        if let Err(error) = crate::agent::fallback::resend::withdraw(&self.hub, &self.cfg.id, &gone) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't withdraw a waiting resend");
        }
        if self.cfg.is_thread() {
            // The task's next report and a session that picks it up again no longer quote what was taken back.
            let user = removed.iter().filter(|e| e.kind == EntryKind::User.as_str() && e.data["from"] != "host");
            work::unhear(&self.hub, &self.cfg, &user.map(|e| work::written(&e.data)).collect::<Vec<_>>());
        }
        if self.open_card.as_ref().is_some_and(|card| gone.contains(&card.id.as_str())) {
            self.open_card = None;
        }
        self.forget_session();
        self.drop_parked();
        self.drop_handoff();
        self.owe_rewind();
        let folder = if folder { self.rewind_folder(&entry).await } else { Folder::Kept };
        self.hub.emit_bot(&self.cfg.id);
        let text = entry.data["text"].as_str().unwrap_or_default().to_owned();
        Ok(Rewound { text, removed: removed.len(), folder })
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
