//! File copies run outside the actor; publication still belongs to its original turn. Artifact cards post the same way.
use super::Actor;
use crate::analytics::{self, Event, Refused};
use crate::chat::files::{self, Snapshot};
use crate::chat::group::across;
use crate::chat::replies::with_quote;
use crate::store::EntryKind;
use anyhow::{Result, anyhow, ensure};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::mpsc;

type Reply = super::Handover<()>;
pub(super) struct Completed {
    epoch: u64,
    text: Option<String>,
    quote: Option<Value>,
    cancelled: Arc<AtomicBool>,
    reply: Reply,
    result: Result<Snapshot>,
}

pub(super) struct FileShares {
    epoch: u64,
    pub summary: Option<String>,
    pending: Vec<Arc<AtomicBool>>,
    pub tx: mpsc::UnboundedSender<Completed>,
    pub rx: mpsc::UnboundedReceiver<Completed>,
}
impl Default for FileShares {
    fn default() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self { epoch: 0, summary: None, pending: Vec::new(), tx, rx }
    }
}
impl FileShares {
    pub fn cancel(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        for flag in self.pending.drain(..) {
            flag.store(true, Ordering::Release);
        }
    }
}
impl Drop for FileShares {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Actor {
    pub(super) fn begin_file(
        &mut self,
        source: String,
        name: Option<String>,
        text: Option<String>,
        quote: Option<Value>,
        cancelled: Arc<AtomicBool>,
        reply: Reply,
    ) {
        let voice = text.is_some();
        if let Err(error) = self.can_send_file() {
            self.report_file(voice, Some(&error));
            reply.answer(|| Err(error));
            return;
        }
        self.files.pending.retain(|flag| !flag.load(Ordering::Acquire));
        if self.files.pending.len() >= 4 {
            let error = Refused::error("busy", "too many pending file shares");
            self.report_file(voice, Some(&error));
            reply.answer(|| Err(error));
            return;
        }
        self.files.pending.push(cancelled.clone());
        let epoch = self.files.epoch;
        // A thread's file is its bot's: it shows in that chat, and outlives the thread.
        let root = files::root(self.cfg.owner());
        let cwd = PathBuf::from(&self.cfg.cwd);
        let tx = self.files.tx.clone();
        // A sandboxed agent doesn't get a file through Codync that its sandbox hides from it.
        let reader = crate::sandbox::reader(&self.hub.store, &self.cfg);
        tokio::spawn(async move {
            let flag = cancelled.clone();
            let result = tokio::task::spawn_blocking(move || {
                files::snapshot(&root, &cwd, &source, name.as_deref(), &flag, reader.as_ref())
            })
            .await;
            let result = result.map_err(anyhow::Error::from).and_then(std::convert::identity);
            let _ = tx.send(Completed { epoch, text, quote, cancelled, reply, result });
        });
    }

    /// A file goes where `send_message` would: the bot's own chat, or the room its group chat answers. A routine's run
    /// replies with its last text instead.
    fn can_send_file(&self) -> Result<()> {
        self.turn_writes()?;
        if self.in_routine() {
            return Err(Refused::error(
                "not_here",
                "send_file isn't available in a routine's run: mention the file's path in your reply",
            ));
        }
        Ok(())
    }

    /// A turn that may still write into the chat: one is running, and the user hasn't stopped it.
    fn turn_writes(&self) -> Result<()> {
        if self.stop_requested {
            return Err(Refused::error("no_turn", "turn is stopping"));
        }
        if self.active_workflow.is_some() {
            return Err(Refused::error("not_here", "send_file and artifact cards aren't available in a workflow step"));
        }
        if self.turn.is_none() {
            return Err(Refused::error(
                "no_turn",
                "no turn is running: between turns, tell the user with send_message",
            ));
        }
        Ok(())
    }

    /// A published artifact's card (`chat::artifacts`, its entry's `data`): a message of the turn, like a shared file.
    /// A routine's run posts it too: its lane is the bot's own chat, and that is where the user reads what the run
    /// published (`#380`). A group chat's goes in the room it answers, as its messages do.
    pub(super) fn post_artifact(&mut self, data: Value) -> Result<String> {
        self.turn_writes()?;
        let text = data["text"].as_str().unwrap_or_default().to_owned();
        self.close_seg();
        let entry =
            self.add_for_user(EntryKind::Agent, data).ok_or_else(|| anyhow!("couldn't save the artifact card"))?;
        self.files.summary = Some(text);
        self.set_activity("Working…");
        Ok(entry.id)
    }

    pub(super) fn finish_file(&mut self, completed: Completed) {
        self.files.pending.retain(|flag| !Arc::ptr_eq(flag, &completed.cancelled));
        let voice = completed.text.is_some();
        // A call that gave up waiting was told the file wasn't shared: it never is.
        let Some(reply) = completed.reply.claim() else {
            self.report_file(voice, Some(&Refused::error("cancelled", "file sharing cancelled")));
            return;
        };
        let result = (|| {
            if completed.epoch != self.files.epoch || completed.cancelled.load(Ordering::Acquire) {
                return Err(Refused::error("cancelled", "file sharing cancelled"));
            }
            self.can_send_file()?;
            ensure!(self.hub.store.bot(&self.cfg.id)?.is_some_and(|bot| !bot.deleted), "bot was deleted");
            let mut snapshot = completed.result.map_err(|e| Refused::error("unreadable", format!("{e:#}")))?;
            if completed.text.is_some() && !snapshot.meta.plays_in_chat {
                return Err(Refused::error(
                    "not_voice",
                    "text goes only with a voice note: an mp3, m4a, wav or aac file up to 20 MiB",
                ));
            }
            self.close_seg();
            let text = match completed.text {
                Some(text) => self.post_voice_note(text, &snapshot, completed.quote)?,
                None => self.post_file(&snapshot, completed.quote)?,
            };
            snapshot.commit();
            self.files.summary = Some(text);
            self.set_activity("Working…");
            Ok(())
        })();
        self.report_file(voice, result.as_ref().err());
        let _ = reply.send(result);
    }

    /// `file_shared`: where the file went (`source`), and how it ended, a refusal's category in `error`. Never the
    /// file, its name or its path.
    fn report_file(&self, voice: bool, failure: Option<&anyhow::Error>) {
        let mut p =
            Map::from_iter([("source".into(), self.cfg.chat_kind().into()), ("voiceNote".into(), voice.into())]);
        match failure {
            None => p.insert("outcome".into(), "shared".into()),
            Some(error) => {
                p.insert("outcome".into(), "failed".into());
                p.insert("error".into(), analytics::category(error).into())
            }
        };
        analytics::capture(&self.hub, Event::FileShared, p);
    }

    /// A file message: the card, with its name and size for a reader without one.
    fn post_file(&mut self, snapshot: &Snapshot, quote: Option<Value>) -> Result<String> {
        // interface-text-ok: a file by its name and size, for a reader without its card
        let text = format!("{} ({} bytes)", snapshot.meta.name, snapshot.meta.size);
        let data = with_quote(json!({"text": text, "final": true, "files": [snapshot.meta]}), quote);
        let shared = self.add_for_user(EntryKind::Agent, data);
        let shared = shared.ok_or_else(|| anyhow!("couldn't save the file message"))?;
        across::writing::shares(&self.hub, &self.cfg.id, &shared);
        Ok(text)
    }

    /// A message carrying a voice note: one bubble, the player over the text, sent like `send_message`.
    fn post_voice_note(&mut self, text: String, snapshot: &Snapshot, quote: Option<Value>) -> Result<String> {
        let text = self.cited(text);
        let data = with_quote(json!({"text": text, "final": true, "files": [snapshot.meta], "voiceNote": true}), quote);
        let saved = self.add_for_user(EntryKind::Agent, data);
        if let Some(shared) = &saved {
            across::writing::shares(&self.hub, &self.cfg.id, shared);
        }
        self.record_sent(saved, text.clone())?;
        Ok(text)
    }
}
