//! Reconcile the original queue entries of a terminal Edit draft after a mirror rewind.

use super::{App, Entry, Overlay, Reply, ThreadRecall, ThreadSheet, user_send_row};
use crate::analytics::reported::Reported;
use crate::tui::app::After;
use crate::tui::net::ThreadWrite;
use serde_json::{Value, json};
use uuid::Uuid;

const CHECK_FAILED: &str = "Couldn't confirm the original message. Your draft was kept.";
const ALREADY_SENT: &str = "The original message was already sent. Your draft was kept.";

pub(in crate::tui) struct DraftRecall {
    thread: String,
    entry: String,
    seq: i64,
    host: Option<(String, Option<String>)>,
    state: State,
}

#[derive(Clone, Copy)]
enum State {
    Recalled(u64),
    Checking { epoch: u64, connection: u64, request: Uuid },
    Checked { epoch: u64, connection: u64 },
    Sent { epoch: u64, connection: u64 },
    Uncertain,
}

pub(super) enum DraftSend {
    Normal,
    Edit { link: ThreadWrite, restored: bool },
    Wait,
}

impl DraftRecall {
    pub(super) fn new(app: &App, recall: &ThreadRecall, entry: &str) -> Self {
        Self {
            thread: recall.thread.clone(),
            entry: entry.to_owned(),
            seq: recall.seq,
            host: app.thread_draft_host().map(|(host, computer)| (host.to_owned(), computer.map(str::to_owned))),
            state: State::Recalled(recall.epoch),
        }
    }

    pub(super) fn same_entry(&self, other: &Self) -> bool {
        self.thread == other.thread && self.entry == other.entry && self.host == other.host
    }

    pub(super) fn leave_thread(&mut self) {
        if matches!(self.state, State::Checking { .. }) {
            self.state = State::Uncertain;
        }
    }

    fn matches_target(&self, app: &App, sheet: &ThreadSheet) -> bool {
        self.thread == sheet.thread && self.same_host(app.thread_draft_host())
    }

    pub(super) fn same_host(&self, host: Option<(&str, Option<&str>)>) -> bool {
        self.host.as_ref().map(|(host, computer)| (host.as_str(), computer.as_deref())) == host
    }
}

impl App {
    pub(super) fn check_thread_draft(&mut self, sheet: &mut ThreadSheet) -> DraftSend {
        let epoch = self.mirror_epoch();
        if sheet.recalls.is_empty() {
            return DraftSend::Normal;
        }
        let Some(connection) = self.confirmed_thread_connection().filter(|_| self.thread_drafts_confirmed()) else {
            self.flash(CHECK_FAILED);
            return DraftSend::Wait;
        };
        if sheet.recalls.iter().all(|recall| {
            recall.matches_target(self, sheet) && matches!(recall.state, State::Recalled(e) if e == epoch)
        }) {
            return DraftSend::Edit { link: self.thread_write_link(connection), restored: false };
        }
        for index in 0..sheet.recalls.len() {
            let recall = &sheet.recalls[index];
            if recall.host.is_none() || !recall.matches_target(self, sheet) {
                self.flash(CHECK_FAILED);
                return DraftSend::Wait;
            }
            match recall.state {
                State::Recalled(e) if e == epoch => {}
                State::Checked { epoch: e, connection: c } if (e, c) == (epoch, connection) => {}
                State::Sent { epoch: e, connection: c } if (e, c) == (epoch, connection) => {
                    self.flash(ALREADY_SENT);
                    return DraftSend::Wait;
                }
                State::Checking { epoch: e, connection: c, .. } if (e, c) == (epoch, connection) => {
                    self.flash("Checking the original message…");
                    return DraftSend::Wait;
                }
                _ => {
                    let request = Uuid::new_v4();
                    self.sheet(
                        "history",
                        json!({"botId": recall.thread, "beforeSeq": recall.seq.saturating_add(1), "limit": 1}),
                        Reply::ThreadDraftChecked { request, epoch, connection, recalled: false },
                    );
                    sheet.recalls[index].state = State::Checking { epoch, connection, request };
                    self.flash("Checking the original message…");
                    return DraftSend::Wait;
                }
            }
        }
        DraftSend::Edit { link: self.thread_write_link(connection), restored: true }
    }

    fn thread_write_link(&self, connection: u64) -> ThreadWrite {
        ThreadWrite { connection, receipts: self.send_receipts.clone() }
    }

    pub(in crate::tui) fn thread_draft_checked(
        &mut self,
        request: Uuid,
        connection: u64,
        recalled: bool,
        answer: Result<&Value, &str>,
    ) {
        if !self.thread_drafts_confirmed() || self.rpc_mirror_connection() != Some(connection) {
            return;
        }
        let epoch = self.mirror_epoch();
        let checking = |recall: &DraftRecall| {
            matches!(recall.state, State::Checking { epoch: e, connection: c, request: r }
                if (e, c, r) == (epoch, connection, request))
        };
        let Some((sheet_index, recall_index)) = self.overlays.iter().enumerate().find_map(|(index, overlay)| {
            let Overlay::Thread(sheet) = overlay else { return None };
            Some((index, sheet.recalls.iter().position(checking)?))
        }) else {
            return;
        };
        let Overlay::Thread(sheet) = &self.overlays[sheet_index] else { return };
        let recall = &sheet.recalls[recall_index];
        let current = recall.matches_target(self, sheet)
            && sheet.task(self).is_some_and(|task| task.talk && task.thread.as_deref() == Some(&sheet.thread));
        let state = match answer.ok().filter(|_| current) {
            Some(value) if recalled => removal_answer(value, epoch, connection),
            Some(value) => match self.restored_draft_delivery(recall, value, connection) {
                Delivery::Sent => State::Sent { epoch, connection },
                Delivery::Absent => State::Checked { epoch, connection },
                Delivery::Uncertain => State::Uncertain,
                Delivery::Queued => {
                    let request = Uuid::new_v4();
                    self.client.spawn_thread_recall(
                        self.thread_write_link(connection),
                        json!({"botId": sheet.bot, "taskId": sheet.task, "entryId": recall.entry,
                            "via": "key", "draftMerged": true}),
                        After::Sheet(Reply::ThreadDraftChecked { request, epoch, connection, recalled: true }),
                        self.tx.clone(),
                    );
                    let Overlay::Thread(sheet) = &mut self.overlays[sheet_index] else { return };
                    sheet.recalls[recall_index].state = State::Checking { epoch, connection, request };
                    return;
                }
            },
            None => State::Uncertain,
        };
        let Overlay::Thread(sheet) = &mut self.overlays[sheet_index] else { return };
        sheet.recalls[recall_index].state = state;
        match state {
            State::Checked { .. } => self.flash("Draft kept. Press Enter to send."),
            State::Sent { .. } => {
                self.track(Reported::TuiRestoredThreadDraftDeliveryBlocked);
                self.flash(ALREADY_SENT);
            }
            _ => self.flash(CHECK_FAILED),
        }
    }

    fn restored_draft_delivery(&self, recall: &DraftRecall, value: &Value, connection: u64) -> Delivery {
        match value["entries"].as_array().map(Vec::as_slice) {
            Some([]) => Delivery::Absent,
            Some([value]) => {
                let Some((owner, row)) = Entry::parse(value) else { return Delivery::Uncertain };
                if owner != recall.thread
                    || row.seq > recall.seq
                    || !self.send_receipts.accept_rpc_revision(connection, row.rev.unwrap_or_default())
                {
                    return Delivery::Uncertain;
                }
                if row.id != recall.entry {
                    return Delivery::Absent;
                }
                if row.seq != recall.seq || !user_send_row(&row) || !self.thread_entries.agrees_with(&owner, &row) {
                    return Delivery::Uncertain;
                }
                match row.data["status"].as_str() {
                    _ if row.data["removed"] == true => Delivery::Absent,
                    Some("queued") => Delivery::Queued,
                    None | Some("sent" | "completed") => Delivery::Sent,
                    _ => Delivery::Uncertain,
                }
            }
            _ => Delivery::Uncertain,
        }
    }
}

fn removal_answer(value: &Value, epoch: u64, connection: u64) -> State {
    match value["refused"].as_str() {
        Some("sent") => State::Sent { epoch, connection },
        None if value["text"].is_string() && value["attachments"].is_array() => State::Checked { epoch, connection },
        _ => State::Uncertain,
    }
}

enum Delivery {
    Absent,
    Queued,
    Sent,
    Uncertain,
}
