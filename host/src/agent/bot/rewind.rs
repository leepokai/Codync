//! Rewind: the user takes a chat back to one of their own messages. That message and everything after it are taken
//! back (marked `removed`, which every client already hides and no bot, model or list reads), the session is let go,
//! and the next message starts a new one told the chat up to that point as its own (`Change::Rewind`): no agent
//! truncates a session over ACP. With `folder`, the bot's own folder goes back to the version it was at when that
//! message's turn started (`versions::restore`). What left the chat (messages to other bots, tasks, routines,
//! artifacts) stays. A running turn of this chat is stopped first; the rewind happens once the running turn has ended
//! (`next_in_queue`).

use super::{Actor, Queued, RecallAsk, RecallRefused, Recalled};
use crate::agent::{versions, workspace};
use crate::analytics::{self, Event};
use crate::chat::work;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind};
use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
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
            Self::NotFound => "That message isn't in this chat.",
            Self::Removed => "That message was already taken back.",
            Self::NotUsers => "Only your own messages can be rewound to",
            Self::Superseded => "Another rewind came after it.",
        })
    }
}

impl std::error::Error for Refused {}

/// Where a stopped batch of the user's own messages is rewound from: its earliest stored message, down to its lowest
/// turn above 0. A message that joined the turn of a sign-in's go-on is stored with turn 0, which is no place in the
/// chat's turns: with it as the floor the turn before's late reply would go too.
fn batch_point(given: Vec<Entry>) -> Option<(Entry, i64)> {
    let from_turn = given.iter().map(|e| e.turn).filter(|t| *t > 0).min().unwrap_or(0);
    given.into_iter().min_by_key(|e| e.seq).map(|e| (e, from_turn))
}

/// One of the user's own messages (not one the host wrote for them).
fn own_message(e: &Entry) -> bool {
    e.kind == EntryKind::User.as_str() && e.data["from"] != "host"
}

/// The option of approval `card` that refuses its call alone, which its turn goes on after; none offered dismisses it.
fn refusal(card: &Entry) -> Option<String> {
    let mut options = card.data["options"].as_array().into_iter().flatten();
    options.find(|o| o["kind"] == "reject_once")?["optionId"].as_str().map(str::to_owned)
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
            self.stop_in_place().await;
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

    /// The rewind waiting, once no turn runs, nor a compaction in place.
    pub(super) async fn finish_rewind(&mut self) {
        if self.turn.is_some() || self.in_place.is_some() {
            return;
        }
        let Some(pending) = self.rewinding.take() else { return };
        let result = self.rewound(&pending.entry, pending.entry.turn, pending.folder).await.map(|(done, _)| done);
        match &result {
            Ok(done) => {
                let p = json!({
                    "outcome": "rewound",
                    "folder": done.folder,
                    "removed": done.removed,
                    "stopped": pending.stopped,
                    "via": "menu",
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
        let p = json!({"outcome": "failed", "reason": reason, "thread": self.cfg.is_thread(), "via": "menu"});
        analytics::capture(&self.hub, Event::ChatRewound, p.as_object().cloned().unwrap_or_default());
    }

    /// Takes the chat back to `entry`, lets the session go and owes the next message a recap; with `folder`, brings
    /// the bot's folder back too; earlier turns' entries stored after it stay (`from_turn`, `Store::rewind_entries`).
    /// The message's text, for the user's message box, and the entries taken back.
    async fn rewound(&mut self, entry: &Entry, from_turn: i64, folder: bool) -> Result<(Rewound, Vec<Entry>)> {
        // The message may have gone meanwhile (a Stop's cancelled message is still there; an unqueue isn't).
        let entry = self.rewind_point(&entry.id)?;
        let removed = self.hub.rewind_entries(&self.cfg.id, entry.seq, from_turn)?;
        let gone: HashSet<&str> = removed.iter().map(|e| e.id.as_str()).collect();
        // Messages that waited after it never go out.
        self.queue.retain(|q| !matches!(q, Queued::User { entry_id, .. } if gone.contains(entry_id.as_str())));
        // Nor do those waiting to go out again once a limit resets.
        if let Err(error) = crate::agent::fallback::resend::withdraw(&self.hub, &self.cfg.id, &gone) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't withdraw a waiting resend");
        }
        if self.cfg.is_thread() {
            // The task's next report and a session that picks it up again no longer quote what was taken back.
            let user = removed.iter().filter(|e| e.kind == EntryKind::User.as_str() && work::users_words(&e.data));
            work::unhear(&self.hub, &self.cfg, &user.map(|e| work::written(&e.data)).collect::<Vec<_>>());
            work::taken_out(&self.hub, &self.cfg, |id| gone.contains(id));
        }
        self.drop_open_card_if(|card| gone.contains(&card));
        for waited in removed.iter().filter(|e| e.data["status"] == "queued") {
            self.answer_taken_back(waited);
        }
        self.tell_threads_cards_taken_back(&removed);
        self.forget_session();
        self.drop_parked();
        self.drop_handoff();
        self.owe_rewind();
        let folder = if folder { self.rewind_folder(&entry).await } else { Folder::Kept };
        self.hub.emit_bot(&self.cfg.id);
        let text = entry.data["text"].as_str().unwrap_or_default().to_owned();
        Ok((Rewound { text, removed: removed.len(), folder }, removed))
    }

    /// The waiting cards of other actors (a thread's, in this chat: `work::card_actor`) among `removed` no longer wait,
    /// and leave no thread stuck on what no one can answer any more (#847): each hears which of its choice cards went,
    /// an approval's call is refused, and the messages a sign-in or folder trust card held go out again, so its agent
    /// goes on, or asks on a card of its own if it still must.
    fn tell_threads_cards_taken_back(&self, removed: &[Entry]) {
        use crate::chat::decision::{self, Status};
        let mut taken: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for card in removed {
            let actor = work::card_actor(card);
            // The copy of a page's card goes alone: the page still has it.
            if actor == self.cfg.id || decision::is_on_page(card) {
                continue;
            }
            let pending = Status::of(&card.data) == Some(Status::Pending);
            let request = &card.data["connectionRequest"];
            let let_go = if pending && decision::is_card(card) {
                taken.entry(actor.clone()).or_default().push(card.id.clone());
                Ok(())
            } else if pending && card.kind == EntryKind::Permission.as_str() {
                crate::chat::side::cards::press(&self.hub, card, refusal(card))
            } else if request["status"] == "pending" {
                let held = request["entryIds"].as_array().into_iter().flatten().filter_map(Value::as_str);
                crate::market::agent_sign_in::send_again(&self.hub, held)
            } else {
                Ok(())
            };
            if let Err(error) = let_go {
                tracing::warn!(thread = actor, error = format!("{error:#}"), "couldn't let a card a rewind took go");
            }
        }
        for (actor, ids) in taken {
            let _ = self.hub.send_cmd(&actor, super::Cmd::CardsTakenBack { ids });
        }
    }

    /// `recallStopped`, ↑ in the empty box right after a Stop: the message the stopped turn started with comes back to
    /// the box, with the queued ones the Stop dropped, by a rewind to it that leaves the folder as it is. Only while
    /// the turn's "Stopped." notice is still the last thing in the bot's own chat and no turn runs.
    pub(super) async fn recall_stopped(&mut self, ask: RecallAsk) -> Result<Recalled, RecallRefused> {
        let mut p = json!({"via": "up_after_stop", "thread": false, "draftMerged": ask.draft_merged});
        let answer = match self.stopped_message() {
            Some((entry, from_turn)) => self.rewound(&entry, from_turn, false).await.map_err(|error| {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't recall the stopped message");
                "other"
            }),
            None => Err("not_stopped"),
        };
        let answer = answer.map(|(done, taken)| {
            let own: Vec<&Value> = taken.iter().filter(|e| own_message(e)).map(|e| &e.data).collect();
            p["outcome"] = "rewound".into();
            p["removed"] = done.removed.into();
            p["messages"] = own.len().into();
            p["folder"] = json!(Folder::Kept);
            p["stopped"] = false.into();
            p["agent"] = self.cfg.backend.clone().into();
            Recalled::merged(own)
        });
        if let Err(reason) = answer {
            p["outcome"] = "failed".into();
            p["reason"] = reason.into();
        }
        analytics::capture(&self.hub, Event::ChatRewound, p.as_object().cloned().unwrap_or_default());
        answer.map_err(|_| RecallRefused::Gone)
    }

    /// The message a Stop just interrupted, with the turn the rewind goes back to: the earliest stored of the user's
    /// own the stopped turn was given and the lowest turn among them (all of a batch come back, not only its last,
    /// also one Send now moved ahead), while that turn's "Stopped." notice is the last entry of the bot's own chat
    /// (anything after it, a new message or a task's report, means the moment passed). A turn the user's messages
    /// didn't start (a compaction, a routine) has none: a Stop of it never takes an answered message back.
    fn stopped_message(&self) -> Option<(Entry, i64)> {
        if self.turn.is_some() || self.rewinding.is_some() || self.cfg.is_thread() {
            return None;
        }
        let last = self.hub.store.history(&self.cfg.id, i64::MAX, 1).ok()?.pop()?;
        let stopped = last.kind == EntryKind::Notice.as_str() && last.data["stopReason"] == "cancelled";
        if !stopped {
            return None;
        }
        // Messages already taken back left with their own notice: an older Stop's notice under them brings none.
        let given = self.turn_entries.iter().filter_map(|id| self.hub.store.entry(id));
        batch_point(given.filter(|e| e.data["removed"] != true && own_message(e)).collect())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn message(seq: i64, turn: i64) -> Entry {
        let data = json!({"text": format!("m{seq}")});
        Entry {
            id: format!("e{seq}"),
            seq,
            bot_id: "b".into(),
            rev: seq,
            kind: "user".into(),
            turn,
            data,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_stopped_batch_goes_back_from_its_earliest_message_to_its_lowest_real_turn() {
        // Queued during turn 4 (turn 5), then one Send now moved ahead (turn 6, stored later), and one that joined a
        // sign-in's go-on (turn 0).
        let (point, from_turn) = batch_point(vec![message(30, 6), message(12, 5), message(40, 0)]).unwrap();
        assert_eq!((point.seq, from_turn), (12, 5), "turn 0 never lowers the floor");
        let (point, from_turn) = batch_point(vec![message(40, 0)]).unwrap();
        assert_eq!((point.seq, from_turn), (40, 0));
        assert!(batch_point(Vec::new()).is_none());
    }
}
