use std::collections::VecDeque;
use std::sync::Arc;

use crate::analytics::reported::Reported;
use crate::chat::artifacts::Artifact;
use crate::tui::app::App;
use crate::tui::net::artifacts::{ArtifactCopy, ArtifactTo, CONNECT_TO_OPEN, ExportPermit};

use super::LibraryItem;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(in crate::tui) struct ArtifactExports {
    copies: VecDeque<(String, Arc<ArtifactCopy>)>,
    active: Option<Active>,
    offline_exports: u32,
}

struct Active {
    id: String,
    chat: String,
    artifact: String,
    version: Option<Artifact>,
    epoch: u64,
    connection: Option<u64>,
    permit: ExportPermit,
}

impl Drop for Active {
    fn drop(&mut self) {
        self.permit.revoke();
    }
}

impl ArtifactExports {
    fn keep(&mut self, chat: String, copy: Arc<ArtifactCopy>) {
        self.copies.retain(|(from, held)| *from != chat || held.artifact.id != copy.artifact.id);
        self.copies.push_front((chat, copy));
        self.copies.truncate(8);
    }

    pub(super) fn retain_version(&mut self, artifact: &Artifact) {
        self.copies.retain_mut(|(_, held)| {
            if held.artifact.id != artifact.id {
                return true;
            }
            if held.artifact.bot_id != artifact.bot_id
                || held.artifact.size != artifact.size
                || held.artifact.sha256 != artifact.sha256
            {
                return false;
            }
            if held.artifact != *artifact {
                Arc::make_mut(held).artifact = artifact.clone();
            }
            true
        });
        if let Some(active) = &self.active
            && active.artifact == artifact.id
            && active.version.as_ref().is_some_and(|current| current != artifact)
        {
            active.permit.revoke();
        }
    }

    pub(super) fn keep_library_artifacts(&mut self, bot: &str, rows: &[LibraryItem]) {
        let listed = |artifact: &Artifact| {
            artifact.bot_id != bot || rows.iter().any(|row| matches!(row, LibraryItem::Artifact(a) if a == artifact))
        };
        self.copies.retain(|(_, held)| listed(&held.artifact));
        if let Some(active) = &self.active
            && active.version.as_ref().is_some_and(|version| !listed(version))
        {
            active.permit.revoke();
        }
    }
}

impl App {
    pub(in crate::tui) fn fetch_artifact(&mut self, bot: &str, artifact: &str, to: ArtifactTo) {
        let connection = self.rpc_mirror_connection();
        let permit = ExportPermit::default();
        let cached = if self.online { None } else { self.offline_copy(bot, artifact).cloned() };
        let version = cached.as_ref().map(|copy| copy.artifact.clone());
        let download = if let Some(copy) = cached {
            self.client.export_cached_artifact(copy, to, permit.clone(), self.tx.clone())
        } else {
            if self.artifact_identity().is_some() && (!self.online || connection.is_none()) {
                self.flash(CONNECT_TO_OPEN);
                return;
            }
            self.client.fetch_artifact(bot.to_owned(), artifact.to_owned(), to, permit.clone(), self.tx.clone())
        };
        self.artifact_exports.active = Some(Active {
            id: download.id.clone(),
            chat: bot.to_owned(),
            artifact: artifact.to_owned(),
            version,
            epoch: self.mirror_epoch(),
            connection,
            permit,
        });
        self.download = Some(download);
        self.flash(match to {
            ArtifactTo::Browser => "Opening the artifact… · f cancels",
            ArtifactTo::Downloads => "Saving the artifact… · f cancels",
        });
    }

    fn offline_copy(&self, bot: &str, artifact: &str) -> Option<&Arc<ArtifactCopy>> {
        if !self.accepts_mirror_reply(self.mirror_epoch()) {
            return None;
        }
        let (_, copy) =
            self.artifact_exports.copies.iter().find(|(chat, copy)| chat == bot && copy.artifact.id == artifact)?;
        let known = self.artifact_titles.artifacts.get(artifact)?;
        (known.connection == self.mirror_connection()
            && known.artifact == copy.artifact
            && copy.identity() == self.artifact_identity())
        .then_some(copy)
    }

    pub(super) fn offline_library_artifacts(&self, bot: &str) -> Vec<LibraryItem> {
        self.artifact_exports
            .copies
            .iter()
            .filter_map(|(chat, copy)| {
                (chat == bot)
                    .then(|| self.offline_copy(bot, &copy.artifact.id))
                    .flatten()
                    .map(|copy| LibraryItem::Artifact(copy.artifact.clone()))
            })
            .collect()
    }

    pub(in crate::tui) fn accept_artifact_read(&mut self, id: &str, copy: Arc<ArtifactCopy>) -> bool {
        let Some(active) = self.artifact_exports.active.as_ref().filter(|active| active.id == id) else { return false };
        let connection = self.mirror_connection();
        let identity = copy.identity();
        let artifact = &copy.artifact;
        if self.download.as_ref().is_none_or(|job| job.id != id)
            || !self.accepts_mirror_reply(active.epoch)
            || active.connection != self.rpc_mirror_connection()
            || identity.is_some_and(|identity| self.artifact_identity() != Some(identity))
            || self.artifact_titles.artifacts.get(&artifact.id).is_some_and(|known| {
                known.connection == connection
                    && known.artifact != *artifact
                    && (known.is_newer_than(artifact, connection)
                        || known.artifact.rev == artifact.rev && artifact.rev > 0)
            })
        {
            return false;
        }
        if identity.is_some() {
            if !self.send_receipts.accept_library_revision(connection, artifact.rev) {
                return false;
            }
            let chat = active.chat.clone();
            self.remember_artifact(artifact);
            if let Some(active) = &mut self.artifact_exports.active {
                active.version = Some(artifact.clone());
            }
            self.artifact_exports.keep(chat, copy);
        }
        true
    }

    pub(in crate::tui) fn finish_artifact_export(&mut self, id: &str) {
        if self.artifact_exports.active.as_ref().is_some_and(|active| active.id == id) {
            self.artifact_exports.active = None;
        }
    }

    pub(in crate::tui) fn artifact_read_refused(&mut self, id: &str) {
        if let Some(active) = self.artifact_exports.active.as_ref().filter(|active| active.id == id) {
            self.artifact_exports
                .copies
                .retain(|(chat, copy)| *chat != active.chat || copy.artifact.id != active.artifact);
        }
    }

    pub(in crate::tui) fn discard_artifact_exports(&mut self) {
        self.artifact_exports.copies.clear();
        self.revoke_artifact_export();
    }

    pub(in crate::tui) fn revoke_artifact_export(&mut self) {
        self.artifact_exports.active = None;
    }

    pub(in crate::tui) fn discard_bot_artifacts(&mut self, bot: &str) {
        self.artifact_exports.copies.retain(|(chat, copy)| chat != bot && copy.artifact.bot_id != bot);
        if self.artifact_exports.active.as_ref().is_some_and(|active| {
            active.chat == bot || active.version.as_ref().is_some_and(|version| version.bot_id == bot)
        }) {
            self.artifact_exports.active = None;
        }
    }

    pub(in crate::tui) fn record_offline_artifact_export(&mut self) {
        if self.analytics != Some(false) {
            self.artifact_exports.offline_exports = self.artifact_exports.offline_exports.saturating_add(1);
            if self.online && self.rpc_mirror_connection().is_some() {
                self.report_offline_artifact_exports();
            }
        }
    }

    pub(in crate::tui) fn report_offline_artifact_exports(&mut self) {
        for _ in 0..std::mem::take(&mut self.artifact_exports.offline_exports) {
            self.track(Reported::ArtifactOfflineExportUsed);
        }
    }

    pub(in crate::tui) fn forget_offline_artifact_exports(&mut self) {
        self.artifact_exports.offline_exports = 0;
    }
}
