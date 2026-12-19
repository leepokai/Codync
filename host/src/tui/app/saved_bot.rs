use serde_json::Value;
use uuid::Uuid;

use super::{After, App, Focus, Overlay};

const UNCONFIRMED_SAVE: &str = "Couldn't confirm the save. Try again.";

#[derive(Clone, Copy)]
pub struct Save {
    request: Uuid,
    epoch: u64,
    connection: Option<u64>,
}

#[derive(Clone)]
pub(super) struct Receipt {
    save: Save,
    bot: String,
    rev: Option<i64>,
}

#[derive(Clone)]
pub struct Check {
    receipt: Receipt,
    connection: u64,
    before: HeldRevision,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeldRevision {
    Missing,
    Present(Option<i64>),
    Deleted(i64),
}

impl HeldRevision {
    fn accepts(self, incoming: Option<i64>, before: Option<Self>) -> bool {
        match self {
            Self::Missing => before.is_none_or(|before| before == self),
            Self::Present(seen) => before == Some(self) || incoming >= seen,
            Self::Deleted(at) => incoming > Some(at),
        }
    }
}

impl App {
    pub(in crate::tui) fn bot_save(&self, request: Uuid) -> Save {
        Save {
            request,
            epoch: self.mirror_epoch,
            connection: self.send_receipt_ready.then(|| self.rpc_mirror_connection()).flatten(),
        }
    }

    pub(super) fn bot_saved(&mut self, save: Save, result: Result<Value, String>) {
        if !self.accepts_mirror_reply(save.epoch) {
            return;
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => return self.save_failed(save, error),
        };
        let bot = &value["bot"];
        let Some(id) = bot["id"].as_str() else { return self.save_failed(save, UNCONFIRMED_SAVE.into()) };
        let rev = bot["rev"].as_i64();
        if !save
            .connection
            .is_some_and(|connection| self.send_receipts.accept_rpc_revision(connection, rev.unwrap_or_default()))
        {
            self.saved_bots.push(Receipt { save, bot: id.to_owned(), rev });
            self.check_saved_bots();
            return;
        }
        let held = self.held_bot_revision(id);
        if held.accepts(rev, None) {
            self.upsert_bot(bot, false);
        } else if matches!(held, HeldRevision::Deleted(_)) {
            return self.save_failed(save, UNCONFIRMED_SAVE.into());
        }
        self.finish_save(save, id);
    }

    pub(super) fn check_saved_bots(&mut self) {
        let Some(connection) = self.rpc_mirror_connection().filter(|_| self.send_receipt_ready) else { return };
        for receipt in std::mem::take(&mut self.saved_bots) {
            let Some(host) = self.stream_host.clone() else {
                self.save_failed(receipt.save, UNCONFIRMED_SAVE.into());
                continue;
            };
            let before = self.held_bot_revision(&receipt.bot);
            let bot = receipt.bot.clone();
            self.client.spawn_bot_snapshot(
                bot,
                host,
                After::SavedBot(Check { receipt, connection, before }),
                self.tx.clone(),
            );
        }
    }

    pub(super) fn saved_bot_checked(&mut self, check: Check, result: Result<Value, String>) {
        let Check { receipt, connection, before } = check;
        let Receipt { save, bot: id, rev } = &receipt;
        if !self.accepts_mirror_reply(save.epoch) {
            return;
        }
        let row = result
            .ok()
            .and_then(|mut v| v.get_mut("bot").map(Value::take))
            .filter(|row| row["id"].as_str() == Some(id.as_str()));
        let current_rev = row.as_ref().and_then(|row| row["rev"].as_i64());
        if !self.send_receipts.accept_rpc_revision(connection, current_rev.unwrap_or_default()) {
            self.saved_bots.push(receipt);
            self.check_saved_bots();
            return;
        }
        if let Some(row) = row {
            let held = self.held_bot_revision(id);
            if held.accepts(current_rev, Some(before)) {
                self.upsert_bot(&row, false);
            }
            if matches!(self.held_bot_revision(id), HeldRevision::Present(seen) if seen >= *rev) {
                self.finish_save(*save, id);
                return;
            }
        }
        self.save_failed(*save, UNCONFIRMED_SAVE.into());
    }

    fn held_bot_revision(&self, id: &str) -> HeldRevision {
        if let Some(&deleted) = self.bot_deletions.get(id) {
            return HeldRevision::Deleted(deleted);
        }
        self.bots.get(id).map_or(HeldRevision::Missing, |bot| HeldRevision::Present(bot.rev))
    }

    fn finish_save(&mut self, save: Save, id: &str) {
        let Some(i) = self.overlays.iter().position(|overlay| save_request(overlay) == Some(save.request)) else {
            return;
        };
        let created =
            matches!(&self.overlays[i], Overlay::NewBot(_) | Overlay::Group(super::GroupForm { group_id: None, .. }));
        self.overlays.remove(i);
        if created {
            self.select(id);
            self.chat_page = true;
            self.focus = Focus::Chat;
            self.typing = true;
        }
    }

    fn save_failed(&mut self, save: Save, error: String) {
        for (request, note) in self.overlays.iter_mut().filter_map(save_fields_mut) {
            if *request == Some(save.request) {
                *request = None;
                *note = Some(error);
                return;
            }
        }
    }
}

fn save_request(overlay: &Overlay) -> Option<Uuid> {
    match overlay {
        Overlay::Form(form) => form.saving,
        Overlay::NewBot(form) => form.saving,
        Overlay::Group(form) => form.saving,
        _ => None,
    }
}

fn save_fields_mut(overlay: &mut Overlay) -> Option<(&mut Option<Uuid>, &mut Option<String>)> {
    match overlay {
        Overlay::Form(form) => Some((&mut form.saving, &mut form.error)),
        Overlay::NewBot(form) => Some((&mut form.saving, &mut form.error)),
        Overlay::Group(form) => Some((&mut form.saving, &mut form.error)),
        _ => None,
    }
}
