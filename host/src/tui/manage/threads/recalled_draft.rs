//! Reconcile the original queue entries of a terminal Edit draft after a mirror rewind.

use super::{
    App, Confirm, ConfirmAct, Entry, Overlay, Reply, ThreadDraft, ThreadDraftKey, ThreadRecall, ThreadSheet, tr,
    user_send_row,
};
use crate::analytics::reported::Reported;
use crate::tui::app::After;
use crate::tui::manage::scroll::Scroll;
use crate::tui::net::files::DraftFile;
use crate::tui::net::{ThreadWrite, UPDATE_FOR_THREAD_WRITE};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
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
    Recalled { epoch: u64, connection: u64 },
    Checking { epoch: u64, connection: u64, request: Uuid },
    Checked { epoch: u64, connection: u64 },
    Sent { epoch: u64, connection: u64 },
    Uncertain,
}

pub(super) enum DraftSend {
    Normal,
    Edit(ThreadWrite),
    Wait,
}

impl DraftRecall {
    pub(super) fn new(recall: &ThreadRecall, entry: &str) -> Self {
        Self {
            thread: recall.thread.clone(),
            entry: entry.to_owned(),
            seq: recall.seq,
            host: recall.host.clone(),
            state: State::Recalled { epoch: recall.epoch, connection: recall.connection },
        }
    }

    pub(super) fn thread(&self) -> &str {
        &self.thread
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
            recall.matches_target(self, sheet)
                && matches!(recall.state, State::Recalled { epoch: e, connection: c } if (e, c) == (epoch, connection))
        }) {
            return DraftSend::Edit(self.thread_write_link(connection));
        }
        for index in 0..sheet.recalls.len() {
            let recall = &sheet.recalls[index];
            if recall.host.is_none() || !recall.matches_target(self, sheet) {
                self.flash(CHECK_FAILED);
                return DraftSend::Wait;
            }
            match recall.state {
                State::Recalled { epoch: e, connection: c } if (e, c) == (epoch, connection) => {}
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
        DraftSend::Edit(self.thread_write_link(connection))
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
                        json!({"botId": sheet.bot, "taskId": sheet.task, "expectedThreadId": recall.thread, "entryId": recall.entry,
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
            _ if current && recalled && answer == Err(UPDATE_FOR_THREAD_WRITE) => self.flash(UPDATE_FOR_THREAD_WRITE),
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

pub(in crate::tui) struct MovedThreadDraft {
    sheet: Uuid,
    replacement: String,
    epoch: u64,
    connection: u64,
    items: Vec<(ThreadDraftKey, Uuid)>,
    selected: usize,
    stale: bool,
    download: Option<String>,
    pub(in crate::tui) scroll: Scroll,
}

impl MovedThreadDraft {
    pub(super) fn download_id(&self) -> Option<&str> {
        self.download.as_deref()
    }

    pub(in crate::tui) fn position(&self) -> (usize, usize) {
        (self.selected + 1, self.items.len())
    }
}

impl ThreadDraft {
    pub(in crate::tui) fn kept_text(&self) -> &str {
        &self.text
    }

    pub(in crate::tui) fn kept_files(&self) -> impl Iterator<Item = (String, Option<DraftFile>)> + '_ {
        let local = self.files.iter().map(|path| {
            let name =
                path.file_name().map_or_else(|| tr("File").into_owned(), |name| name.to_string_lossy().into_owned());
            let source = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| crate::chat::files::name(name).ok())
                .map(|_| DraftFile::Local(path.clone()));
            (name, source)
        });
        let uploaded = self.uploaded.iter().map(|meta| {
            let name = meta["name"].as_str().unwrap_or("File").to_owned();
            let source = (|| {
                Some(DraftFile::Upload {
                    id: Uuid::parse_str(meta["id"].as_str()?).ok()?,
                    name: crate::chat::files::name(meta["name"].as_str()?).ok()?,
                    size: meta["size"].as_u64().filter(|size| *size <= crate::chat::uploads::MAX_FILE)?,
                })
            })();
            (name, source)
        });
        local.chain(uploaded)
    }
}

impl App {
    fn moved_thread_drafts<'a>(
        &'a self,
        sheet: &'a ThreadSheet,
    ) -> impl Iterator<Item = (&'a ThreadDraftKey, &'a ThreadDraft)> {
        let current = self.can_review_moved_thread_draft(sheet);
        self.thread_recalls.iter().filter(move |(key, draft)| {
            current
                && key.bot == sheet.bot
                && key.task == sheet.task
                && key.thread != sheet.thread
                && draft.belongs_to(self.thread_draft_host(), &key.thread)
        })
    }

    fn can_review_moved_thread_draft(&self, sheet: &ThreadSheet) -> bool {
        self.thread_drafts_confirmed()
            && self.artifact_identity().is_some()
            && sheet.task(self).is_some_and(|task| task.thread.as_deref() == Some(&sheet.thread))
    }

    pub(in crate::tui) fn has_moved_thread_draft(&self, sheet: &ThreadSheet) -> bool {
        self.moved_thread_drafts(sheet).next().is_some()
    }

    pub(super) fn open_moved_thread_draft(&self, sheet: &ThreadSheet) -> Option<MovedThreadDraft> {
        let connection = self.rpc_mirror_connection()?;
        let mut items: Vec<_> =
            self.moved_thread_drafts(sheet).map(|(key, draft)| (key.clone(), draft.version)).collect();
        if items.is_empty() {
            return None;
        }
        items.sort_unstable();
        self.track(Reported::MovedThreadEditOpened);
        Some(MovedThreadDraft {
            sheet: sheet.sheet_id,
            replacement: sheet.thread.clone(),
            epoch: self.mirror_epoch(),
            connection,
            items,
            selected: 0,
            stale: false,
            download: None,
            scroll: Scroll::default(),
        })
    }

    pub(in crate::tui) fn reviewed_thread_draft(
        &self,
        review: &MovedThreadDraft,
        parent: Option<&Overlay>,
    ) -> Option<&ThreadDraft> {
        let Some(Overlay::Thread(sheet)) = parent else { return None };
        if review.stale
            || !self.accepts_mirror_reply(review.epoch)
            || self.rpc_mirror_connection() != Some(review.connection)
            || sheet.sheet_id != review.sheet
            || sheet.thread != review.replacement
        {
            return None;
        }
        let (wanted, version) = &review.items[review.selected];
        let draft = self.thread_recalls.get(wanted)?;
        (self.can_review_moved_thread_draft(sheet)
            && wanted.bot == sheet.bot
            && wanted.task == sheet.task
            && wanted.thread != sheet.thread
            && draft.version == *version
            && draft.belongs_to(self.thread_draft_host(), &wanted.thread))
        .then_some(draft)
    }

    pub(in crate::tui) fn invalidate_stale_thread_reviews(&mut self) {
        for index in 1..self.overlays.len() {
            let Overlay::MovedThreadDraft(review) = &self.overlays[index] else { continue };
            if !review.stale && self.reviewed_thread_draft(review, self.overlays.get(index - 1)).is_none() {
                let Overlay::MovedThreadDraft(review) = &mut self.overlays[index] else { continue };
                review.stale = true;
                let download = review.download.take();
                self.stop_kept_download(download.as_deref());
            }
        }
    }

    pub(super) fn stop_kept_download(&mut self, id: Option<&str>) -> bool {
        if id.is_some() && self.download.as_ref().is_some_and(|download| Some(download.id.as_str()) == id) {
            self.cancel_download()
        } else {
            false
        }
    }

    pub(in crate::tui) fn moved_thread_draft_key(
        &mut self,
        mut review: MovedThreadDraft,
        k: KeyEvent,
    ) -> Option<Overlay> {
        if matches!(k.code, KeyCode::Esc | KeyCode::Char('q')) {
            self.stop_kept_download(review.download.as_deref());
            return None;
        }
        let Some(draft) = self.reviewed_thread_draft(&review, self.overlays.last()) else {
            self.stop_kept_download(review.download.as_deref());
            return Some(Overlay::MovedThreadDraft(review));
        };
        match k.code {
            KeyCode::Tab | KeyCode::BackTab if review.items.len() > 1 => {
                self.stop_kept_download(review.download.take().as_deref());
                let count = review.items.len();
                let step = if k.code == KeyCode::Tab { 1 } else { count - 1 };
                review.selected = (review.selected + step) % count;
                review.scroll = Scroll::default();
            }
            KeyCode::Char('f') if k.kind == KeyEventKind::Press && k.modifiers.is_empty() => {
                let files: Vec<_> = draft.kept_files().filter_map(|(_, file)| file).collect();
                if !self.stop_kept_download(review.download.take().as_deref()) && !files.is_empty() {
                    if self.download.is_some() {
                        self.flash("Another download is running");
                    } else {
                        let link = self.thread_write_link(review.connection);
                        let original = review.items[review.selected].0.thread.clone();
                        let download = self.client.download_draft_files(link, original, files, self.tx.clone());
                        review.download = Some(download.id.clone());
                        self.download = Some(download);
                        self.flash("Downloading… · f cancels");
                    }
                }
            }
            KeyCode::Char('d') if k.kind == KeyEventKind::Press && k.modifiers.is_empty() => {
                self.overlays.push(Overlay::MovedThreadDraft(review));
                self.overlays.push(Overlay::Confirm(Confirm {
                    title: tr("Discard the draft and its attachments?").into_owned(),
                    detail: "Only the draft from the original thread is discarded.".into(),
                    note: String::new(),
                    button: "Discard",
                    act: ConfirmAct::DiscardMovedThreadDraft,
                }));
                return None;
            }
            _ => {
                review.scroll.key(k);
            }
        }
        Some(Overlay::MovedThreadDraft(review))
    }

    pub(in crate::tui) fn discard_moved_thread_draft(&mut self) {
        let [.., parent, Overlay::MovedThreadDraft(review)] = self.overlays.as_slice() else { return };
        if self.reviewed_thread_draft(review, Some(parent)).is_none() {
            self.flash("Draft changed. Go back and reopen Draft kept.");
            return;
        }
        let key = review.items[review.selected].0.clone();
        let download = review.download.clone();
        self.stop_kept_download(download.as_deref());
        self.thread_recalls.remove(&key);
        self.overlays.pop();
        self.flash("Draft discarded");
    }
}
