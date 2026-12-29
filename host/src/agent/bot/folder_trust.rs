//! A turn its agent refused because it doesn't trust the folder (Cursor's "Workspace Trust Required",
//! `codync_agent::trust`): the card that asks the user whether it may (`market::folder_trust`), where they are, holding
//! the turn's messages. Codync never answers for them: no other agent takes the turn over meanwhile
//! (`fallback::reason::of`), and the agent gets its official trust flag only once they said Trust. A thread's task
//! waits, needing the user (`Held::FolderTrust`); Not now stops the bot, or ends the thread's task, saying why.

use super::held::Held;
use super::{Actor, NoticeStyle};
use crate::chat::work::Outcome;
use crate::hub::BotStatus;
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::Lane;

impl Actor {
    /// When `e` is the agent's refusal of an untrusted folder: puts the card in the chat, which sends this turn's
    /// messages again once the user trusts the folder. Whether it did. A command the user set never gets the trust
    /// flag, so Trust couldn't help it: its turn fails with the agent's own words, which say to add the flag.
    pub(super) fn invite_folder_trust(&mut self, e: &anyhow::Error) -> bool {
        if !codync_agent::trust::refused(e)
            || codync_agent::trust::flag(&self.cfg.backend).is_none()
            || super::launch::has_own_command(&self.cfg)
        {
            return false;
        }
        let folder = crate::agent::folder_trust::subject(&self.hub.store, &self.cfg);
        let held = self.held_for_sign_in().to_vec();
        let mark = crate::chat::work::mark(&self.hub.store, &self.cfg);
        let (bot, lane) = match &mark {
            Some(mark) => (mark.bot.as_str(), Lane::main(&mark.bot)),
            // A group chat asks in its room, as its bot.
            None => (self.author(), self.lane.for_user(&self.cfg.id)),
        };
        let backend = self.cfg.backend.clone();
        let asked = crate::market::folder_trust::invite(&self.hub, bot, &lane, &backend, &folder, &held, mark.as_ref());
        if let Err(error) = asked {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't ask to trust the folder");
            return false;
        }
        let name = self.named(&backend, None);
        if mark.is_some() {
            self.notice(&format!("Asked in the chat to trust this folder for {name}."), NoticeStyle::Info);
        }
        if !held.is_empty() {
            self.relay.held = Some(Held::FolderTrust { name, backend });
        }
        true
    }

    /// After a thread's turn ended: a task that waits for the user to trust its folder needs them, and they are told
    /// so in its bot's chat.
    pub(super) fn wait_for_folder_trust(&self, held: Option<&Held>) {
        let Some(held @ Held::FolderTrust { .. }) = held else { return };
        if let Ok(Some(chat)) = self.hub.store.bot(self.cfg.owner()) {
            let title = format!("{} needs you", self.cfg.name);
            push::notify(
                &self.hub,
                &self.alert_target(chat.config),
                None,
                Words::Ours(&title),
                Words::Ours(&held.needs().unwrap_or_default()),
                AlertKind::NeedsInput,
                AlertSource::Card,
                None,
            );
        }
    }

    /// `Cmd::FolderNotTrusted`: the user said Not now on its folder trust card. The bot stops with the reason; a
    /// thread's task ends with it, unless a turn runs now (a later message started the agent some other way).
    pub(super) fn folder_not_trusted(&mut self, name: &str) {
        if self.turn.is_some() {
            return;
        }
        let reason = format!("{name} didn't start: you didn't trust this folder for it. Your next message asks again.");
        self.notice(&reason, NoticeStyle::Error);
        if self.cfg.is_thread() {
            self.turn_over(Outcome::start_failed(&anyhow::anyhow!("{reason}")));
        }
        self.hub.set_runtime(&self.id(), |r| {
            r.status = BotStatus::Failed;
            r.activity = format!("{name} doesn't trust this folder");
        });
    }
}
