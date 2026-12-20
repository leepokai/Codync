//! A task's thread, opened from its row on the Details page: its thread's own transcript (everything the thread did,
//! whatever session it was in), what the thread put in the bot's chat as the chat shows it (its cards answer here too;
//! `↵` on a picked one shows it there), and its composer: the user writes to the thread of the bot's own task as to a
//! chat.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};
use tokio::task::AbortHandle;
use uuid::Uuid;

use super::super::app::{
    After, App, Confirm, ConfirmAct, Editor, Entry, Kind, Overlay, Queued, SEND_EVENT_GRACE, ThreadRecall, WorkTask,
    card_to_answer, is_shared,
};
use super::super::l10n::tr;
use super::super::net::{FreshThreadNonce, SendMode, artifacts::ArtifactTo};
use super::scroll::up_from_end;
use super::{Fields, Input, Reply, Submit, ctrl, open_browser};
use crate::analytics::reported::{Link, Reported};
use crate::chat::work::pull::Pull;
use serde::Deserialize as _;

mod recalled_draft;
pub(in crate::tui) use recalled_draft::MovedThreadDraft;
use recalled_draft::{DraftRecall, DraftSend};

/// Each thread's transcript by thread id, apart from every chat: its entries by `seq`, with the `rev` they came at.
#[derive(Default)]
pub struct ThreadEntries {
    rows: HashMap<String, BTreeMap<i64, ThreadRow>>,
    removals: HashMap<String, PendingThreadRemoval>,
}

struct ThreadRow {
    entry: Entry,
    // Point history can hide a stale queue copy without fabricating a Host removal event.
    absent_through: Option<i64>,
}

impl ThreadRow {
    fn stale_queue_copy(&self, row: &Entry) -> bool {
        self.absent_through.is_some_and(|rev| row.rev.unwrap_or_default() <= rev)
            && self.entry.id == row.id
            && row.queued()
            && row.data["removed"] != true
    }
}

struct PendingThreadRemoval {
    bot: String,
    task: String,
    thread: String,
    seq: i64,
    rev: i64,
    epoch: u64,
    connection: u64,
    check: Option<(Uuid, i64)>,
}

impl ThreadEntries {
    fn keep(&mut self, thread: &str, e: Entry) {
        let rev = e.rev.unwrap_or(0);
        let held = self.rows.entry(thread.to_owned()).or_default();
        if held.get(&e.seq).is_none_or(|held| {
            let known = held.entry.rev.unwrap_or(0);
            !held.stale_queue_copy(&e)
                && (known < rev
                    || (known == rev
                        && !intentional_recall(&e)
                        && (held.entry.data["removed"] != true || e.data["removed"] == true)))
        }) {
            if (!e.queued() || e.data["removed"] == true)
                && self.removals.get(&e.id).is_some_and(|r| r.thread == thread && r.seq == e.seq)
            {
                self.removals.remove(&e.id);
            }
            held.insert(e.seq, ThreadRow { entry: e, absent_through: None });
        }
    }

    fn accepts_removal(&self, thread: &str, row: &Entry) -> bool {
        self.rows.get(thread).and_then(|rows| rows.get(&row.seq)).is_none_or(|held| {
            let rev = held.entry.rev.unwrap_or(0);
            rev < row.rev.unwrap_or(0)
                || (rev == row.rev.unwrap_or(0) && held.entry.id == row.id && held.entry.data["removed"] == true)
        })
    }

    fn agrees_with(&self, thread: &str, row: &Entry) -> bool {
        self.rows.get(thread).and_then(|rows| rows.get(&row.seq)).is_none_or(|held| {
            !held.stale_queue_copy(row)
                && (held.entry.rev.unwrap_or(0) < row.rev.unwrap_or(0)
                    || (held.entry.id == row.id && held.entry.data["removed"] != true))
        })
    }

    /// `thread`'s entries, oldest first, without a message the user took back.
    pub fn of(&self, thread: &str) -> impl Iterator<Item = &Entry> {
        self.rows
            .get(thread)
            .into_iter()
            .flat_map(BTreeMap::values)
            .filter_map(|row| (row.absent_through.is_none() && row.entry.data["removed"] != true).then_some(&row.entry))
    }

    /// The user's messages that wait for their turn in `thread`'s thread, oldest (the next to go) first. What the
    /// thread was told there (its task, another thread's or an outside app's words) is no message of theirs.
    pub fn queued(&self, thread: &str) -> Vec<&Entry> {
        self.of(thread).filter(|e| e.queued() && !e.told()).collect()
    }

    fn forget(&mut self, thread: &str) {
        self.rows.remove(thread);
        self.removals.retain(|_, removal| removal.thread != thread);
    }

    pub(in crate::tui) fn discard_removals(&mut self) {
        self.removals.clear();
    }
}

/// How often the pull request of the thread on screen is looked up again, as the other apps do.
const PR_REFRESH: Duration = Duration::from_mins(2);

/// How the transcript `threadEntries` answers with stands.
pub enum Fetched {
    Loading,
    Failed(String),
    Loaded,
}

#[derive(Clone, Copy)]
pub(in crate::tui) enum ThreadNavigationBlock {
    Sending,
    Draft,
}

impl ThreadNavigationBlock {
    pub(in crate::tui) fn in_overlays(overlays: &[Overlay]) -> Option<Self> {
        let mut threads = overlays.iter().filter_map(|overlay| match overlay {
            Overlay::Thread(thread) => Some(thread),
            _ => None,
        });
        if threads.clone().any(ThreadSheet::send_in_flight) {
            Some(Self::Sending)
        } else {
            threads.any(ThreadSheet::has_draft).then_some(Self::Draft)
        }
    }

    pub(in crate::tui) fn label(self) -> Cow<'static, str> {
        tr(match self {
            Self::Sending => "Sending…",
            Self::Draft => "Draft kept",
        })
    }
}

struct ThreadReceipt {
    thread: String,
    seq: i64,
    id: String,
    rev: i64,
    checking: Cell<Option<u64>>,
    await_stream: Cell<Option<(u64, i64)>>,
    check_at: Instant,
}

pub(in crate::tui) struct ThreadEdit {
    request: Uuid,
    sheet: Uuid,
    bot: String,
    task: String,
    seq: i64,
    rev: i64,
    nonce: String,
    receipt: bool,
    draft: ThreadDraft,
    state: EditState,
}

enum EditState {
    Waiting,
    Removed,
    Uncertain,
}

#[derive(Clone, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::tui) struct ThreadDraftKey {
    bot: String,
    task: String,
    thread: String,
}

impl ThreadDraftKey {
    fn new(bot: &str, task: &str, thread: &str) -> Self {
        Self { bot: bot.into(), task: task.into(), thread: thread.into() }
    }

    pub(in crate::tui) fn belongs_to_bot(&self, bot: &str) -> bool {
        self.bot == bot
    }
}

#[derive(Default)]
pub(in crate::tui) struct ThreadDraft {
    version: Uuid,
    text: String,
    files: Vec<PathBuf>,
    uploaded: Vec<Value>,
    recalled: bool,
    recalls: Vec<DraftRecall>,
}

impl ThreadDraft {
    fn apply(self, sheet: &mut ThreadSheet) {
        sheet.recalls.extend(self.recalls);
        sheet.files.splice(0..0, self.files);
        if self.recalled {
            refill(sheet, &self.text, self.uploaded);
        } else {
            sheet.draft = Editor::with(&crate::tui::app::refilled(&self.text, &sheet.draft.text));
            sheet.uploaded.splice(0..0, self.uploaded);
        }
    }

    fn belongs_to(&self, host: Option<(&str, Option<&str>)>, thread: &str) -> bool {
        !self.recalls.is_empty()
            && self.recalls.iter().all(|recall| recall.same_host(host) && recall.thread() == thread)
    }

    fn prepend(&mut self, draft: Self) {
        self.version = Uuid::new_v4();
        self.text = crate::tui::app::refilled(&draft.text, &self.text);
        self.files.splice(0..0, draft.files);
        self.uploaded.splice(0..0, draft.uploaded);
        self.recalled |= draft.recalled;
        self.recalls.extend(draft.recalls);
    }
}

pub(in crate::tui) struct ThreadSend {
    text: String,
    files: Vec<PathBuf>,
    uploaded: Vec<Value>,
    /// Returned files still at the front of the draft.
    returned_files: usize,
    nonce: String,
    thread: String,
    request: Uuid,
    receipt: Option<ThreadReceipt>,
    removed_on: Option<u64>,
    fresh_nonce: Option<FreshThreadNonce>,
    recalls: usize,
    task: Option<AbortHandle>,
}

fn user_send_row(row: &Entry) -> bool {
    row.kind == Kind::User && !row.id.is_empty() && row.seq > 0
}

fn intentional_recall(row: &Entry) -> bool {
    row.data["removed"] == true && row.data["recalled"].is_number()
}

impl ThreadSend {
    fn nonce(&self) -> &str {
        self.fresh_nonce.as_ref().and_then(FreshThreadNonce::sent).unwrap_or(&self.nonce)
    }

    fn removal_connection(&self) -> Option<u64> {
        self.removed_on.or_else(|| self.fresh_nonce.as_ref().and_then(FreshThreadNonce::unused_connection))
    }

    fn confirmation_thread(&self) -> &str {
        self.receipt.as_ref().map_or(&self.thread, |receipt| &receipt.thread)
    }

    fn matches(&self, row: &Entry) -> bool {
        user_send_row(row) && row.data["removed"] != true && self.matches_nonce(row)
    }

    fn matches_nonce(&self, row: &Entry) -> bool {
        let same_row = |receipt: &ThreadReceipt| row.seq == receipt.seq && row.id == receipt.id;
        if row.data["clientNonce"].is_null() {
            self.receipt.as_ref().is_some_and(same_row)
        } else {
            row.data["clientNonce"].as_str() == Some(self.nonce()) && self.receipt.as_ref().is_none_or(same_row)
        }
    }
}

/// The transcript of the thread that has or had a task, scrolled from the bottom.
pub struct ThreadSheet {
    pub(in crate::tui) sheet_id: Uuid,
    pub bot: String,
    /// The task its heading tells of.
    pub task: String,
    pub thread: String,
    pub fetched: Fetched,
    pub(in crate::tui) read_connection: Option<u64>,
    /// Tool calls show their whole diff and output (`T`).
    pub full: bool,
    /// Lines up from the bottom; the draw keeps the picked line on screen.
    pub scroll: Cell<usize>,
    /// Set by the last draw, for clamping the scroll and paging.
    pub max_scroll: Cell<usize>,
    pub page: Cell<usize>,
    /// What the user writes to the thread.
    pub draft: Editor,
    /// Keys go to the draft (`i` or `↵`) until esc.
    pub typing: bool,
    /// Files dragged onto the terminal while typing, sent with the next message (`⌫` on an empty draft drops the last).
    pub files: Vec<PathBuf>,
    /// Files already on the computer: those of a queued message brought back (`E`), sent again by their upload ids.
    pub uploaded: Vec<Value>,
    /// The draft's text as the last recall left it: ↑ there brings back the message before (`recallQueued`).
    pub recalled: Option<String>,
    pub(in crate::tui) recalls: Vec<DraftRecall>,
    /// The send in flight or retained for retry.
    pub(in crate::tui) sending: Option<Box<ThreadSend>>,
    /// The line of what the thread put in the bot's chat that `↵` shows there (`tab` picks one): that entry's id.
    pub pick: Option<String>,
    /// The heading's link `↵` opens (`l` picks one): its place among [`App::thread_links`].
    pub link: Option<usize>,
    /// When its pull request was last looked up again (`refreshThreadPr`).
    pub pr_asked: Instant,
    /// What the last look answered, with its task's `pr` when it was asked.
    pub pr_answer: Option<PrAnswer>,
}

/// `refreshThreadPr`'s answer for a thread page: its pull request, and its task's `pr` when it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrAnswer {
    pub asked: Option<Pull>,
    pub pr: Option<Pull>,
}

impl ThreadSheet {
    pub fn new(bot: String, task: String, thread: String) -> Self {
        Self {
            sheet_id: Uuid::new_v4(),
            bot,
            task,
            thread,
            fetched: Fetched::Loading,
            read_connection: None,
            full: false,
            scroll: Cell::default(),
            max_scroll: Cell::default(),
            page: Cell::default(),
            draft: Editor::default(),
            typing: false,
            files: Vec::new(),
            uploaded: Vec::new(),
            recalled: None,
            recalls: Vec::new(),
            sending: None,
            pick: None,
            link: None,
            pr_asked: Instant::now(),
            pr_answer: None,
        }
    }

    /// Its pull request: what the last look answered while its task's own `pr` is still what it was when asked (an
    /// older thread, past the bot's `work`, gets it only so), else its task's.
    pub fn pr<'a>(&'a self, task: Option<&'a WorkTask>) -> Option<&'a Pull> {
        let carried = task.and_then(|task| task.pr.as_ref());
        match &self.pr_answer {
            Some(answer) if answer.asked.as_ref() == carried => answer.pr.as_ref(),
            _ => carried,
        }
    }

    /// Its task as the bot's box has it, else as its bot's Details page paged it (an older thread, past the bot's
    /// `work`); none once it was dropped.
    pub fn task<'a>(&self, app: &'a App) -> Option<&'a WorkTask> {
        app.task_of(&self.bot, &self.task)
    }

    pub(in crate::tui) fn confirmed_connection(&self, app: &App) -> Option<u64> {
        app.confirmed_thread_connection().or_else(|| {
            self.read_connection.filter(|c| app.replaying_mirror() && app.thread_read_connection() == Some(*c))
        })
    }

    fn draft_key(&self) -> ThreadDraftKey {
        ThreadDraftKey::new(&self.bot, &self.task, &self.thread)
    }

    fn has_draft(&self) -> bool {
        !self.draft.text.is_empty() || !self.files.is_empty() || !self.uploaded.is_empty()
    }

    pub(in crate::tui) fn send_in_flight(&self) -> bool {
        self.sending.as_ref().is_some_and(|sent| sent.task.is_some())
    }

    pub(in crate::tui) fn can_edit(&self, task: Option<&WorkTask>) -> bool {
        self.typing || self.has_draft() || task.is_some_and(|task| task.talk)
    }

    fn restore_send_files(&mut self) {
        if let Some(sent) = &mut self.sending
            && let Some(task) = sent.task.take()
        {
            task.abort();
            self.files.splice(0..0, sent.files.iter().cloned());
            sent.returned_files = sent.files.len();
        }
    }

    fn finish_send(&mut self) {
        let Some(sent) = self.sending.take() else { return };
        if let Some(task) = sent.task {
            task.abort();
        }
        self.files.drain(..sent.returned_files);
        self.uploaded.retain(|file| !sent.uploaded.contains(file));
        if self.draft.text == sent.text {
            self.draft.clear();
            self.recalls.drain(..sent.recalls.min(self.recalls.len()));
        }
    }

    /// `tab` (`up`) or `⇧tab`: the pick moves to the next line `↵` opens something from (`App::pickable`), up or down;
    /// the first press picks the newest.
    pub(in crate::tui) fn step_pick(&mut self, app: &App, up: bool) {
        let lines: Vec<&str> = app.pickable(&self.bot, &self.thread).into_iter().map(|e| e.id.as_str()).collect();
        let at = self.pick.as_deref().and_then(|p| lines.iter().position(|id| *id == p));
        let next = match at {
            Some(at) if up => at.saturating_sub(1),
            Some(at) => (at + 1).min(lines.len().saturating_sub(1)),
            None => lines.len().saturating_sub(1),
        };
        self.pick = lines.get(next).map(|id| (*id).to_owned());
    }
}

/// Whether one of `work`'s live tasks is `thread`'s: its entries still come.
fn works(work: &[WorkTask], thread: &str) -> bool {
    work.iter().any(|i| i.status.live() && i.thread.as_deref() == Some(thread))
}

impl App {
    /// What `thread` put in `bot`'s chat that its page shows (`is_shared`), oldest first.
    pub fn shared(&self, bot: &str, thread: &str) -> Vec<&Entry> {
        self.lane(bot).into_iter().filter(|e| e.data["thread"]["id"] == thread && is_shared(e)).collect()
    }

    /// What `thread`'s page picks with `tab`, oldest first: what it put in `bot`'s chat, and its requests to other bots.
    pub fn pickable(&self, bot: &str, thread: &str) -> Vec<&Entry> {
        let asked = self.thread_entries.of(thread).filter(|e| e.conversation().is_some());
        let mut lines: Vec<&Entry> = self.shared(bot, thread).into_iter().chain(asked).collect();
        lines.sort_by_key(|e| e.created_at);
        lines
    }

    /// What `s`'s thread put in its bot's chat, and the choice cards of its own transcript (a plan thread's), that
    /// `wanted` takes and the chat's keys act on, as in the chat: the picked one, else the newest.
    fn thread_card(&self, s: &ThreadSheet, wanted: impl Fn(&Entry) -> bool) -> Option<Entry> {
        let own = self.thread_entries.of(&s.thread).filter(|e| e.kind == Kind::Decision);
        let mut cards: Vec<&Entry> = self.shared(&s.bot, &s.thread).into_iter().chain(own).collect();
        cards.sort_by_key(|e| e.created_at);
        card_to_answer(cards.into_iter().filter(|e| wanted(e)), s.pick.as_ref()).cloned()
    }

    /// The chat's keys on what the thread put in its bot's chat: y / a / n / N answer an approval (N then writes to
    /// the thread why), F1… a choice, 1–9 either; `o` opens a picked artifact in the browser, `f` saves a picked
    /// message's files. Whether it took `k`: with nothing of the kind there, the key is the page's.
    fn thread_card_key(&mut self, s: &mut ThreadSheet, k: KeyEvent, talks: bool) -> bool {
        let card = match k.code {
            KeyCode::Char('y' | 'a' | 'n' | 'N') => self.thread_card(s, |e| e.pending() && e.kind == Kind::Permission),
            KeyCode::F(1..=12) => self.thread_card(s, |e| e.pending() && e.kind == Kind::Decision),
            KeyCode::Char('1'..='9') => self.thread_card(s, Entry::pending),
            KeyCode::Char('o' | 'f') => self.thread_card(s, |e| s.pick.as_ref() == Some(&e.id)),
            _ => None,
        };
        let Some(e) = card else { return false };
        match k.code {
            KeyCode::Char(c @ ('y' | 'a' | 'n' | 'N')) => {
                if self.answer_card_kind(&e, c) && c == 'N' {
                    s.typing = talks;
                }
            }
            KeyCode::F(n) => {
                if let Some(option) = e.choices().get(usize::from(n - 1)) {
                    self.answer(&e.id, option);
                }
            }
            KeyCode::Char(c @ '1'..='9') => {
                if let Some(option) = e.answer_options().get((c as usize) - ('1' as usize)) {
                    self.answer(&e.id, option);
                }
            }
            KeyCode::Char('o') => {
                if let Some(artifact) = e.artifact() {
                    self.fetch_artifact(&s.bot, artifact, ArtifactTo::Browser);
                }
            }
            _ => self.save_files(&s.bot, &e.id, &e.data),
        }
        true
    }

    /// Opens the transcript of the thread that has or had `task`; a task no thread took has none.
    pub(in crate::tui) fn open_thread(&mut self, bot: &str, task: &WorkTask) {
        let Some(thread) = task.thread.clone() else { return };
        self.fetch_thread(bot, &thread);
        // Its header names its permissions as its agent lists them.
        if let Some(p) = &task.permissions {
            self.want_models(&p.agent, p.login_profile.as_deref());
            if !task.is_plan() {
                self.refresh_scoped_modes(&thread, &p.agent, p.login_profile.as_deref());
            }
        }
        self.refresh_thread_pr(bot, &thread, task.pr.clone());
        let mut sheet = ThreadSheet::new(bot.to_owned(), task.id.clone(), thread);
        if self.thread_drafts_confirmed() {
            let host = self.stream_draft_owner();
            restore_parked_draft(&mut self.thread_recalls, host.as_ref(), &mut sheet);
        }
        self.overlays.push(Overlay::Thread(sheet));
    }

    fn stream_draft_owner(&self) -> Option<(String, Option<String>)> {
        self.thread_draft_host().map(|(host, computer)| (host.to_owned(), computer.map(str::to_owned)))
    }

    pub(in crate::tui) fn resume_parked_thread_drafts(&mut self) {
        if self.thread_recalls.is_empty() || !self.thread_drafts_confirmed() {
            return;
        }
        let host = self.stream_draft_owner();
        for overlay in self.overlays.iter_mut().rev() {
            if let Overlay::Thread(sheet) = overlay
                && sheet.sending.is_none()
            {
                restore_parked_draft(&mut self.thread_recalls, host.as_ref(), sheet);
            }
        }
    }

    /// Thread `thread` of `bot` shows, its task's `pr` `asked`: its pull request is looked up again.
    fn refresh_thread_pr(&mut self, bot: &str, thread: &str, asked: Option<Pull>) {
        let after = After::ThreadPr { thread: thread.to_owned(), asked };
        self.call("refreshThreadPr", json!({"botId": bot, "threadId": thread}), after);
    }

    /// `refreshThreadPr` answered `v` for `thread`: its open page keeps the answer.
    pub(in crate::tui) fn thread_pr_answered(&mut self, thread: &str, asked: Option<Pull>, v: &Value) {
        let pr = Pull::deserialize(&v["pr"]).ok().filter(|pr| pr.url.starts_with("https://"));
        let answer = PrAnswer { asked, pr };
        for o in &mut self.overlays {
            if let Overlay::Thread(s) = o
                && s.thread == thread
            {
                s.pr_answer = Some(answer.clone());
            }
        }
    }

    /// The thread on top has shown for `PR_REFRESH` since its pull request was last looked up: it is again.
    pub(in crate::tui) fn refresh_shown_thread_pr(&mut self) {
        let Some(Overlay::Thread(s)) = self.overlays.last_mut() else { return };
        if s.pr_asked.elapsed() < PR_REFRESH {
            return;
        }
        s.pr_asked = Instant::now();
        let (bot, thread, task) = (s.bot.clone(), s.thread.clone(), s.task.clone());
        let carried = self.bots.get(&bot).and_then(|b| b.work.iter().find(|i| i.id == task)).and_then(|i| i.pr.clone());
        self.refresh_thread_pr(&bot, &thread, carried);
    }

    fn fetch_thread(&self, bot: &str, thread: &str) {
        if let Some(connection) = self.thread_read_connection() {
            self.sheet(
                "threadEntries",
                json!({"botId": bot, "threadId": thread}),
                Reply::ThreadEntries {
                    bot: bot.to_owned(),
                    thread: thread.to_owned(),
                    epoch: self.mirror_epoch(),
                    connection,
                },
            );
        }
    }

    pub(in crate::tui) fn rewind_threads(&mut self) {
        self.thread_entries = ThreadEntries::default();
        for overlay in &mut self.overlays {
            match overlay {
                Overlay::Confirm(Confirm { act: ConfirmAct::DiscardThreadDraft { entry: Some(_) }, .. }) => {
                    *overlay = Overlay::ThreadDraftKept;
                }
                Overlay::Thread(s) => {
                    (s.fetched, s.read_connection, s.pick) = (Fetched::Loading, None, None);
                    s.scroll.set(0);
                    s.restore_send_files();
                    if let Some(sent) = &mut s.sending {
                        sent.receipt = None;
                        if let Some(fresh) = sent.fresh_nonce.take()
                            && let Some(nonce) = fresh.sent()
                        {
                            nonce.clone_into(&mut sent.nonce);
                        }
                        sent.removed_on = None;
                    }
                }
                _ => {}
            }
        }
    }

    /// The open transcripts load again: a new connection brings none of a thread's entries.
    pub(in crate::tui) fn reload_thread_details(&self) {
        for o in &self.overlays {
            if let Overlay::Thread(s) = o {
                self.fetch_thread(&s.bot, &s.thread);
                self.check_original_thread_send(s);
            }
        }
    }

    pub(in crate::tui) fn check_thread_removals(&mut self) {
        if !self.thread_drafts_confirmed() {
            return;
        }
        let connection = self.mirror_connection();
        for (id, removal) in &mut self.thread_entries.removals {
            if removal.connection == connection {
                continue;
            }
            let Some(held) = self.thread_entries.rows.get(&removal.thread).and_then(|rows| rows.get(&removal.seq))
            else {
                continue;
            };
            if held.absent_through.is_some() || held.entry.id != *id {
                continue;
            }
            // Only a reorder during the read can override an empty history window.
            removal.rev = held.entry.rev.unwrap_or_default();
            let request = Uuid::new_v4();
            removal.connection = connection;
            // A delayed page can include a reorder that predates this read.
            removal.check = Some((request, self.client.rev.load(std::sync::atomic::Ordering::Relaxed)));
            self.client.spawn_call(
                "history",
                json!({"botId": removal.thread, "beforeSeq": removal.seq + 1, "limit": 1}),
                After::History(removal.thread.clone(), request),
                self.tx.clone(),
            );
        }
    }

    pub(in crate::tui) fn thread_removal_checked(
        &mut self,
        thread: &str,
        request: Uuid,
        answer: &Result<Value, String>,
    ) -> bool {
        let Some((id, check, stream_rev)) = self.thread_entries.removals.iter().find_map(|(id, r)| {
            let (token, rev) = r.check?;
            (r.thread == thread && token == request).then_some((id, r, rev))
        }) else {
            return false;
        };
        let (id, seq, rev, epoch, connection) = (id.clone(), check.seq, check.rev, check.epoch, check.connection);
        let same_task =
            self.task_of(&check.bot, &check.task).is_some_and(|task| task.thread.as_deref() == Some(thread));
        if let Some(check) = self.thread_entries.removals.get_mut(&id) {
            check.check = None;
        }
        if same_task
            && self.accepts_mirror_reply(epoch)
            && self.thread_drafts_confirmed()
            && self.rpc_mirror_connection() == Some(connection)
        {
            self.reconcile_thread_removal(thread, &id, (seq, rev), connection, stream_rev, answer);
        }
        true
    }

    fn reconcile_thread_removal(
        &mut self,
        thread: &str,
        id: &str,
        (seq, revision): (i64, i64),
        connection: u64,
        stream_rev: i64,
        answer: &Result<Value, String>,
    ) {
        let entries = match answer {
            Ok(value) => value["entries"].as_array().map(Vec::as_slice),
            Err(error) => {
                tracing::debug!(error, "couldn't check the thread queue after reconnect");
                return;
            }
        };
        let Some(held) = self.thread_entries.rows.get(thread).and_then(|rows| rows.get(&seq)) else {
            return;
        };
        if held.entry.id != id || !held.entry.queued() || held.entry.told() || held.entry.data["removed"] == true {
            return;
        }
        let held_rev = held.entry.rev.unwrap_or_default();
        if let Some([entry]) = entries {
            let Some((owner, row)) = Entry::parse(entry) else { return };
            let rev = row.rev.unwrap_or_default();
            if owner != thread
                || row.id.trim().is_empty()
                || row.id.starts_with("local-")
                || entry["kind"].as_str().is_none_or(|kind| kind.trim().is_empty())
                || row.seq <= 0
                || row.seq > seq
                || rev <= 0
                || !row.data.is_object()
                || (row.seq == seq) != (row.id == id)
            {
                return;
            }
            if row.id == id {
                if row.kind != Kind::User || row.told() || rev < held_rev {
                    return;
                }
                if !self.send_receipts.accept_rpc_revision(connection, rev) {
                    return;
                }
                if rev > held_rev {
                    let delivered =
                        row.data["status"].as_str().is_none_or(|s| matches!(s, "queued" | "sent" | "completed"));
                    self.keep_thread_row(thread, row, delivered, Some(connection));
                }
                return;
            }
        } else if !matches!(entries, Some([])) {
            return;
        }
        if held_rev == revision
            && self.send_receipts.accept_rpc_revision(connection, 0)
            && let Some(row) = self.thread_entries.rows.get_mut(thread).and_then(|rows| rows.get_mut(&seq))
        {
            // A delayed page can still bring back a higher queued revision for the next connection to check.
            row.absent_through = Some(revision.max(stream_rev));
        }
    }

    pub(in crate::tui) fn streamed_thread_send_due(&self) -> bool {
        self.due_streamed_thread_sends().next().is_some()
    }

    pub(in crate::tui) fn check_streamed_thread_sends(&self) {
        for (sheet, sent, receipt) in self.due_streamed_thread_sends() {
            self.check_thread_receipt(sheet, sent, receipt);
        }
    }

    fn due_streamed_thread_sends(&self) -> impl Iterator<Item = (&ThreadSheet, &ThreadSend, &ThreadReceipt)> {
        let now = Instant::now();
        self.overlays.iter().filter_map(move |overlay| {
            let Overlay::Thread(sheet) = overlay else { return None };
            let sent = sheet.sending.as_deref()?;
            let receipt = sent.receipt.as_ref()?;
            let (connection, revision) = receipt.await_stream.get()?;
            ((now >= receipt.check_at || self.client.rev.load(std::sync::atomic::Ordering::Relaxed) >= revision)
                && self.thread_read_connection() == Some(connection)
                && sheet.confirmed_connection(self) == Some(connection)
                && receipt.checking.get() != Some(connection))
            .then_some((sheet, sent, receipt))
        })
    }

    fn check_original_thread_send(&self, s: &ThreadSheet) -> bool {
        let Some(sent) = s.sending.as_ref() else { return false };
        let Some(receipt) = &sent.receipt else { return false };
        if let Some((connection, _)) = receipt.await_stream.get()
            && self.thread_read_connection() == Some(connection)
        {
            return true;
        }
        if receipt.thread == s.thread {
            return receipt.checking.get().is_some_and(|c| self.thread_read_connection() == Some(c));
        }
        self.check_thread_receipt(s, sent, receipt);
        true
    }

    fn check_thread_receipt(&self, s: &ThreadSheet, sent: &ThreadSend, receipt: &ThreadReceipt) {
        if let Some(connection) = s.confirmed_connection(self)
            && self.send_receipts.thread_read_connection() == Some(connection)
            && receipt.checking.get() != Some(connection)
        {
            receipt.await_stream.set(None);
            receipt.checking.set(Some(connection));
            self.sheet(
                "history",
                json!({"botId": receipt.thread, "beforeSeq": receipt.seq.saturating_add(1), "limit": 1}),
                Reply::ThreadSendChecked { request: sent.request, epoch: self.mirror_epoch(), connection },
            );
        }
    }

    pub(in crate::tui) fn thread_send_checked(&mut self, request: Uuid, connection: u64, answer: Result<&Value, &str>) {
        if self.thread_read_connection() != Some(connection) {
            return;
        }
        let confirmed = self.confirmed_thread_connection() == Some(connection);
        let Some(sheet) = self.overlays.iter_mut().find_map(|overlay| {
            let Overlay::Thread(sheet) = overlay else { return None };
            if !confirmed && sheet.read_connection != Some(connection) {
                return None;
            }
            sheet
                .sending
                .as_ref()
                .filter(|sent| sent.request == request)
                .and_then(|sent| sent.receipt.as_ref())
                .is_some_and(|receipt| receipt.checking.get() == Some(connection))
                .then_some(sheet)
        }) else {
            return;
        };
        let Some(sent) = &mut sheet.sending else { return };
        let Some(receipt) = &sent.receipt else { return };
        receipt.checking.set(None);
        let entries = match answer {
            Ok(value) => value["entries"].as_array().map(Vec::as_slice),
            Err(error) => {
                self.flash(error);
                return;
            }
        };
        let row = match entries {
            Some([]) => None,
            Some([value]) => match Entry::parse(value) {
                Some((thread, row)) if thread == receipt.thread && row.seq <= receipt.seq => Some(row),
                _ => return,
            },
            _ => return,
        };
        let revision = row.as_ref().and_then(|row| row.rev).unwrap_or_default();
        if !self.send_receipts.accept_rpc_revision(connection, revision) {
            return;
        }
        if row.as_ref().is_some_and(|row| sent.matches(row) && self.thread_entries.agrees_with(&receipt.thread, row)) {
            sheet.finish_send();
        } else {
            sent.receipt = None;
        }
    }

    /// `threadEntries` answered for `thread`: its entries join what the stream brought. A reload that failed leaves what
    /// the sheet shows.
    pub(in crate::tui) fn thread_fetched(
        &mut self,
        bot: &str,
        thread: &str,
        connection: u64,
        answer: Result<&Value, &str>,
    ) {
        if !self.thread_open(thread) && !self.bots.get(bot).is_some_and(|b| works(&b.work, thread)) {
            return;
        }
        let entries = answer.ok().and_then(|v| v["entries"].as_array());
        let rows: Vec<_> = entries
            .into_iter()
            .flatten()
            .filter_map(Entry::parse)
            .filter_map(|(owner, row)| (owner == thread).then_some(row))
            .collect();
        let revision = rows.iter().filter_map(|row| row.rev).max().unwrap_or_default();
        if !self.send_receipts.accept_rpc_revision(connection, revision) {
            return;
        }
        let confirmed = self.confirmed_thread_connection() == Some(connection)
            || self.replaying_mirror() && self.thread_read_connection() == Some(connection);
        for row in rows {
            self.keep_thread_row(thread, row, confirmed, Some(connection));
        }
        for o in &mut self.overlays {
            if let Overlay::Thread(s) = o
                && s.bot == bot
                && s.thread == thread
            {
                match answer {
                    Ok(_) => {
                        s.fetched = Fetched::Loaded;
                        s.read_connection = entries.map(|_| connection);
                    }
                    Err(e) if matches!(s.fetched, Fetched::Loading) => s.fetched = Fetched::Failed(e.to_owned()),
                    Err(_) => {}
                }
            }
        }
    }

    pub(in crate::tui) fn thread_changed(&mut self, thread: Option<&str>, value: &Value) {
        let Some((owner, row)) = Entry::parse(value) else { return };
        let thread = thread.unwrap_or(&owner);
        if owner != thread {
            return;
        }
        let connection = self.confirmed_thread_connection().filter(|&c| self.send_receipts.accept_rpc_revision(c, 0));
        if let Some(connection) = connection
            && row.data["removed"] == true
        {
            self.confirm_thread_removal(thread, &row, connection);
        }
        self.keep_thread_row(thread, row, connection.is_some(), None);
    }

    fn confirm_thread_removal(&mut self, thread: &str, row: &Entry, connection: u64) {
        if !user_send_row(row) || !self.thread_entries.accepts_removal(thread, row) {
            return;
        }
        let recalled = intentional_recall(row);
        for overlay in &mut self.overlays {
            if let Overlay::Thread(s) = overlay
                && let Some(sent) = &s.sending
                && sent.matches_nonce(row)
            {
                if recalled {
                    if sent.confirmation_thread() == thread
                        && row.rev.is_some_and(|rev| rev > sent.receipt.as_ref().map_or(0, |r| r.rev))
                    {
                        s.finish_send();
                    }
                } else if sent.thread == thread {
                    s.restore_send_files();
                    if let Some(sent) = &mut s.sending {
                        sent.receipt = None;
                        sent.removed_on = Some(connection);
                    }
                }
            }
        }
        self.observe_edit_removal(thread, row, recalled);
    }

    fn keep_thread_row(&mut self, thread: &str, row: Entry, confirmed: bool, read_connection: Option<u64>) {
        if confirmed && self.thread_entries.agrees_with(thread, &row) {
            for overlay in &mut self.overlays {
                if let Overlay::Thread(s) = overlay
                    && let Some(sent) = &s.sending
                    && (sent.confirmation_thread() == thread || s.thread == thread)
                    && sent.matches(&row)
                    && !sent.receipt.as_ref().and_then(|r| r.await_stream.get()).is_some_and(|(connection, rev)| {
                        read_connection == Some(connection)
                            && self.client.rev.load(std::sync::atomic::Ordering::Relaxed) < rev
                    })
                {
                    s.finish_send();
                }
            }
        }
        self.thread_entries.keep(thread, row);
    }

    fn thread_open(&self, thread: &str) -> bool {
        self.overlays.iter().any(|o| matches!(o, Overlay::Thread(s) if s.thread == thread))
    }

    /// A bot's box changed from `before` to `now`: the transcript of a thread that no longer works goes, unless it is
    /// being read.
    pub(in crate::tui) fn threads_ended(&mut self, before: &[WorkTask], now: &[WorkTask]) {
        for thread in before.iter().filter(|i| i.status.live()).filter_map(|i| i.thread.as_deref()) {
            if !self.thread_open(thread) && !works(now, thread) {
                self.thread_entries.forget(thread);
            }
        }
    }

    /// `bot`'s box changed: an open transcript whose task another thread took since (tried again, or replaced)
    /// follows that one, so it reads the same attempt its heading and Stop are about.
    pub(in crate::tui) fn follow_threads(&mut self, bot: &str) {
        let Some(work) = self.bots.get(bot).map(|b| &b.work) else { return };
        let host = self.stream_draft_owner();
        let host = host.as_ref().map(|(host, computer)| (host.as_str(), computer.as_deref()));
        let mut moved = Vec::new();
        for o in &mut self.overlays {
            if let Overlay::Thread(s) = o
                && s.bot == bot
                && let Some(thread) = work.iter().find(|i| i.id == s.task).and_then(|i| i.thread.clone())
                && thread != s.thread
            {
                if s.sending.is_none()
                    && let Some(origin) = s.recalls.first().map(DraftRecall::thread)
                    && s.recalls.iter().all(|recall| recall.thread() == origin && recall.same_host(host))
                {
                    let key = ThreadDraftKey::new(&s.bot, &s.task, origin);
                    for recall in &mut s.recalls {
                        recall.leave_thread();
                    }
                    let draft = ThreadDraft {
                        version: Uuid::nil(),
                        text: std::mem::take(&mut s.draft).text,
                        files: std::mem::take(&mut s.files),
                        uploaded: std::mem::take(&mut s.uploaded),
                        recalled: s.recalled.take().is_some(),
                        recalls: std::mem::take(&mut s.recalls),
                    };
                    self.thread_recalls.entry(key).or_default().prepend(draft);
                    s.typing = false;
                }
                moved.push((std::mem::replace(&mut s.thread, thread), s.thread.clone()));
                (s.fetched, s.read_connection, s.pick) = (Fetched::Loading, None, None);
                s.scroll.set(0);
            }
        }
        for (old, new) in moved {
            self.fetch_thread(bot, &new);
            if !self.thread_open(&old) && !works(work, &old) {
                self.thread_entries.forget(&old);
            }
        }
    }

    pub(in crate::tui) fn thread_sent(
        &mut self,
        request: Uuid,
        connection: Option<u64>,
        answer: Result<&Value, String>,
    ) {
        let Some((index, s, sent)) = self.overlays.iter().enumerate().find_map(|(index, o)| {
            let Overlay::Thread(s) = o else { return None };
            let sent = s.sending.as_ref().filter(|sent| sent.request == request && sent.task.is_some())?;
            Some((index, s, sent))
        }) else {
            return;
        };
        let row = answer.as_ref().ok().and_then(|v| Entry::parse(&v["entry"]));
        if let Some((thread, row)) = &row
            && row.data["removed"] == true
            && user_send_row(row)
            && thread == &sent.thread
            && sent.matches_nonce(row)
            && let Some(connection) = connection.filter(|&c| self.confirmed_thread_connection() == Some(c))
            && self.send_receipts.accept_rpc_revision(connection, row.rev.unwrap_or_default())
        {
            self.confirm_thread_removal(thread, row, connection);
            self.thread_entries.keep(thread, row.clone());
            if let Overlay::Thread(s) = &mut self.overlays[index] {
                s.restore_send_files();
            }
            return;
        }
        let delivered = row.filter(|(thread, row)| {
            (thread == &sent.thread || thread == &s.thread)
                && user_send_row(row)
                && row.data["removed"] != true
                && (row.data["clientNonce"].is_null() || row.data["clientNonce"].as_str() == Some(sent.nonce()))
                && self.thread_entries.agrees_with(thread, row)
        });
        let current = s.confirmed_connection(self);
        let stream = delivered.as_ref().and_then(|(_, row)| {
            let connection = connection.filter(|c| Some(*c) == current)?;
            let revision = row.rev.unwrap_or_default();
            self.send_receipts.accept_rpc_revision(connection, revision).then_some((connection, revision))
        });
        let Overlay::Thread(s) = &mut self.overlays[index] else { return };
        s.restore_send_files();
        if let Some((thread, row)) = delivered
            && let Some(sent) = &mut s.sending
        {
            sent.receipt = Some(ThreadReceipt {
                thread,
                seq: row.seq,
                id: row.id,
                rev: row.rev.unwrap_or_default(),
                checking: Cell::default(),
                await_stream: Cell::new(stream),
                check_at: Instant::now() + SEND_EVENT_GRACE,
            });
            if let Some((_, revision)) = stream {
                if self.client.rev.load(std::sync::atomic::Ordering::Relaxed) >= revision
                    && self
                        .thread_entries
                        .rows
                        .get(sent.confirmation_thread())
                        .and_then(|rows| rows.get(&row.seq))
                        .is_some_and(|held| held.absent_through.is_none() && sent.matches(&held.entry))
                {
                    s.finish_send();
                }
                return;
            }
        }
        if let Err(error) = answer {
            self.flash(&error);
        } else if current.is_some()
            && let Overlay::Thread(s) = &self.overlays[index]
            && !self.check_original_thread_send(s)
        {
            self.fetch_thread(&s.bot, &s.thread);
        }
    }

    /// ↵ in the thread's composer: the draft goes to the task's thread. It waits there behind a running turn,
    /// and reopens a task that ended.
    fn send_to_thread(&mut self, s: &mut ThreadSheet) {
        let connection = s.confirmed_connection(self);
        if (self.replaying_mirror() && connection.is_none())
            || !s.task(self).is_some_and(|task| task.talk && task.thread.as_deref() == Some(&s.thread))
            || (s.draft.text.trim().is_empty() && s.files.is_empty() && s.uploaded.is_empty())
        {
            return;
        }
        if s.send_in_flight() || self.check_original_thread_send(s) {
            self.flash("Sending…");
            return;
        }
        let edit = match self.check_thread_draft(s) {
            DraftSend::Normal => None,
            DraftSend::Edit(link) => Some(link),
            DraftSend::Wait => return,
        };
        let text = s.draft.text.trim();
        let retry = s.sending.as_ref().filter(|sent| {
            sent.text.trim() == text
                && sent.returned_files == s.files.len()
                && sent.files == s.files
                && sent.uploaded == s.uploaded
        });
        let mut fresh_nonce = None;
        let (thread, nonce, mode) = match retry {
            Some(sent) => {
                fresh_nonce = sent
                    .removal_connection()
                    .filter(|&c| self.confirmed_thread_connection() == Some(c))
                    .map(|c| FreshThreadNonce::new(c, self.send_receipts.clone()));
                (sent.thread.clone(), sent.nonce().to_owned(), SendMode::ThreadRetry(fresh_nonce.clone()))
            }
            None => (s.thread.clone(), Uuid::new_v4().to_string(), SendMode::Normal),
        };
        let mut body =
            json!({"botId": s.bot, "taskId": s.task, "expectedThreadId": thread, "text": text, "clientNonce": nonce});
        if !s.uploaded.is_empty() {
            body["attachments"] = crate::tui::app::upload_ids(Some(&s.uploaded)).into();
        }
        let files = std::mem::take(&mut s.files);
        let request = Uuid::new_v4();
        let after = After::Sheet(Reply::ThreadSent { request, epoch: self.mirror_epoch(), connection });
        let mode = if let Some(link) = edit { SendMode::ThreadEdit { link, fresh: fresh_nonce.clone() } } else { mode };
        let task = self.send_message(mode, body, files.clone(), after);
        s.sending = Some(Box::new(ThreadSend {
            text: s.draft.text.clone(),
            files,
            uploaded: s.uploaded.clone(),
            returned_files: 0,
            nonce,
            thread,
            request,
            receipt: None,
            removed_on: None,
            fresh_nonce,
            recalls: s.recalls.len(),
            task: Some(task),
        }));
        s.scroll.set(0);
    }

    /// `S` and `D` on the thread's waiting messages, as in a chat: the next one goes now, the last is taken back.
    fn on_thread_queued(&mut self, s: &ThreadSheet, act: Queued) {
        let queued = self.thread_entries.queued(&s.thread);
        let picked = match act {
            Queued::SendNow => queued.first(),
            Queued::Remove => queued.last(),
        };
        let picked = picked.map(|row| (row.id.clone(), row.seq, row.rev));
        let connection = self.thread_drafts_confirmed().then(|| self.mirror_connection());
        if self.on_queued(act, json!({"botId": s.bot, "taskId": s.task}), picked.as_ref().map(|(id, _, _)| id.as_str()))
            && let (Queued::Remove, Some((id, seq, Some(rev))), Some(connection)) = (act, picked, connection)
            && (1..i64::MAX).contains(&seq)
            && rev > 0
            && self.thread_draft_host().is_some()
        {
            let removal = PendingThreadRemoval {
                bot: s.bot.clone(),
                task: s.task.clone(),
                thread: s.thread.clone(),
                seq,
                rev,
                epoch: self.mirror_epoch(),
                connection,
                check: None,
            };
            self.thread_entries.removals.insert(id, removal);
        }
    }

    /// `E`: the thread's last waiting message comes back to its box to edit.
    fn on_thread_recall(&mut self, s: &ThreadSheet) {
        let queued = self.thread_entries.queued(&s.thread);
        let Some(&row) = queued.last() else {
            self.flash("No message waiting");
            return;
        };
        let send = s.sending.as_ref().filter(|sent| sent.confirmation_thread() == s.thread && sent.matches(row));
        let recall = ThreadRecall {
            request: Uuid::new_v4(),
            sheet: s.sheet_id,
            send_request: send.map(|sent| sent.request),
            thread: s.thread.clone(),
            seq: row.seq,
            epoch: self.mirror_epoch(),
            connection: self.mirror_connection(),
            host: self.stream_draft_owner(),
        };
        let draft = !(s.draft.text.trim().is_empty() && s.files.is_empty() && s.uploaded.is_empty());
        let origin = DraftRecall::new(&recall, &row.id);
        let edit = send.map(|sent| ThreadEdit {
            request: recall.request,
            sheet: recall.sheet,
            bot: s.bot.clone(),
            task: s.task.clone(),
            seq: row.seq,
            rev: row.rev.unwrap_or_default().max(sent.receipt.as_ref().map_or(0, |r| r.rev)),
            nonce: sent.nonce().to_owned(),
            receipt: sent.receipt.is_some(),
            draft: ThreadDraft {
                version: Uuid::nil(),
                text: sent.text.clone(),
                files: sent.files.clone(),
                uploaded: sent.uploaded.clone(),
                recalled: false,
                recalls: vec![origin],
            },
            state: EditState::Waiting,
        });
        let entry = row.id.clone();
        if self.recall(json!({"botId": s.bot, "taskId": s.task}), Some(entry.clone()), draft, Some(recall))
            && let Some(edit) = edit
        {
            self.thread_edits.insert((self.mirror_epoch(), s.thread.clone(), entry), edit);
        }
    }

    fn observe_edit_removal(&mut self, thread: &str, row: &Entry, recalled: bool) {
        let key = (self.mirror_epoch(), thread.to_owned(), row.id.clone());
        if let Some(edit) = self.thread_edits.get_mut(&key)
            && row.seq == edit.seq
            && row.rev.is_some_and(|rev| rev > edit.rev)
            && (row.data["clientNonce"].as_str() == Some(edit.nonce.as_str())
                || row.data["clientNonce"].is_null() && edit.receipt)
        {
            if !recalled && !matches!(edit.state, EditState::Removed) {
                self.thread_edits.remove(&key);
            } else if recalled {
                if let Some(files) = row.data["attachments"].as_array()
                    && files.len() == edit.draft.files.len() + edit.draft.uploaded.len()
                    && files.iter().all(|file| file["id"].is_string())
                {
                    edit.draft.files.clear();
                    edit.draft.uploaded.clone_from(files);
                }
                if matches!(edit.state, EditState::Uncertain) {
                    self.recover_thread_edit(&key);
                } else {
                    edit.state = EditState::Removed;
                }
            }
        }
    }

    pub(in crate::tui) fn thread_recall_answered(
        &mut self,
        recall: &ThreadRecall,
        entry: &str,
        definitive: bool,
    ) -> bool {
        let key = (recall.epoch, recall.thread.clone(), entry.to_owned());
        let Some(edit) = self.thread_edits.get_mut(&key).filter(|edit| edit.request == recall.request) else {
            return false;
        };
        let removed = matches!(edit.state, EditState::Removed);
        if definitive {
            self.thread_edits.remove(&key);
            return removed;
        }
        if removed {
            self.recover_thread_edit(&key);
        } else {
            edit.state = EditState::Uncertain;
        }
        false
    }

    fn recover_thread_edit(&mut self, key: &(u64, String, String)) {
        let Some(edit) = self.thread_edits.remove(key) else { return };
        if !self.accepts_mirror_reply(key.0) {
            return;
        }
        if let Some(s) = self.overlays.iter_mut().find_map(|overlay| match overlay {
            Overlay::Thread(s)
                if s.sheet_id == edit.sheet
                    && s.bot == edit.bot
                    && s.task == edit.task
                    && s.thread == key.1
                    && s.sending.is_none() =>
            {
                Some(s)
            }
            _ => None,
        }) {
            edit.draft.apply(s);
        } else {
            self.thread_recalls
                .entry(ThreadDraftKey::new(&edit.bot, &edit.task, &key.1))
                .or_default()
                .prepend(edit.draft);
        }
    }

    /// A recalled message of `task`'s thread for its page's box. A page closed meanwhile gets it when it opens again
    /// (`open_thread`).
    pub(in crate::tui) fn thread_recalled(
        &mut self,
        bot: &str,
        task: &str,
        recall: &ThreadRecall,
        entry: &str,
        text: &str,
        files: Vec<Value>,
    ) -> bool {
        let origin = DraftRecall::new(recall, entry);
        let open = self
            .overlays
            .iter_mut()
            .filter_map(|o| match o {
                Overlay::Thread(s) if s.bot == bot && s.task == task && s.thread == recall.thread => Some(s),
                _ => None,
            })
            .min_by_key(|s| s.sheet_id != recall.sheet);
        if let Some(s) = open {
            let settled = s.sheet_id == recall.sheet
                && recall
                    .send_request
                    .is_some_and(|request| s.sending.as_ref().is_some_and(|sent| sent.request == request));
            if settled {
                s.finish_send();
            }
            if !s.recalls.iter().any(|held| held.same_entry(&origin)) {
                refill(s, text, files);
                s.recalls.push(origin);
            }
            settled
        } else {
            self.thread_recalls.entry(ThreadDraftKey::new(bot, task, &recall.thread)).or_default().prepend(
                ThreadDraft {
                    text: text.to_owned(),
                    uploaded: files,
                    recalled: true,
                    recalls: vec![origin],
                    ..ThreadDraft::default()
                },
            );
            false
        }
    }

    pub(in crate::tui) fn keep_thread_overlays(&self) -> bool {
        ThreadNavigationBlock::in_overlays(&self.overlays).is_some()
    }

    pub(in crate::tui) fn close_thread_overlays(&mut self) {
        let mut closed = Vec::new();
        let mut downloads = Vec::new();
        let mut previous_was_thread = false;
        let mut previous_was_review = false;
        self.overlays.retain(|overlay| {
            let is_thread = if let Overlay::Thread(s) = overlay {
                closed.push((s.bot.clone(), s.thread.clone()));
                true
            } else {
                false
            };
            let is_thread_prompt = previous_was_thread
                && matches!(
                    overlay,
                    Overlay::ThreadDraftKept
                        | Overlay::Confirm(Confirm {
                            act: ConfirmAct::DiscardThreadDraft { .. } | ConfirmAct::StopWork { .. },
                            ..
                        })
                );
            let review = if let Overlay::MovedThreadDraft(review) = overlay {
                downloads.extend(review.download_id().map(str::to_owned));
                true
            } else {
                false
            };
            let review_prompt = previous_was_review
                && matches!(overlay, Overlay::Confirm(Confirm { act: ConfirmAct::DiscardMovedThreadDraft, .. }));
            previous_was_thread = is_thread;
            previous_was_review = review;
            !is_thread && !is_thread_prompt && !review && !review_prompt
        });
        for id in downloads {
            self.stop_kept_download(Some(&id));
        }
        for (bot, thread) in closed {
            self.forget_closed_thread(&bot, &thread);
        }
    }

    fn forget_closed_thread(&mut self, bot: &str, thread: &str) {
        if !self.thread_open(thread) && !self.bots.get(bot).is_some_and(|b| works(&b.work, thread)) {
            self.thread_entries.forget(thread);
        }
    }

    fn close_thread(&mut self, s: ThreadSheet, entry: Option<String>) -> Option<Overlay> {
        if s.send_in_flight() {
            if s.pick.is_none() {
                self.flash("Sending…");
            }
            return Some(Overlay::Thread(s));
        }
        if !s.has_draft() {
            return self.leave_thread(s, entry.as_deref());
        }
        if entry.is_some() && self.keep_thread_overlays() {
            return Some(Overlay::Thread(s));
        }
        self.overlays.push(Overlay::Confirm(Confirm {
            title: tr("Discard the draft and its attachments?").into_owned(),
            detail: String::new(),
            note: String::new(),
            button: "Close",
            act: ConfirmAct::DiscardThreadDraft { entry },
        }));
        Some(Overlay::Thread(s))
    }

    pub(in crate::tui) fn discard_thread_draft(&mut self, entry: Option<&str>) {
        if matches!(self.overlays.last(), Some(Overlay::Thread(_)))
            && let Some(Overlay::Thread(s)) = self.overlays.pop()
            && let Some(overlay) = self.leave_thread(s, entry)
        {
            self.overlays.push(overlay);
        }
    }

    fn leave_thread(&mut self, mut s: ThreadSheet, entry: Option<&str>) -> Option<Overlay> {
        let picked = if let Some(id) = entry {
            let Some(row) = self.pickable(&s.bot, &s.thread).into_iter().find(|row| row.id == id) else {
                s.pick = None;
                return Some(Overlay::Thread(s));
            };
            Some((id, row.pending(), row.conversation().map(str::to_owned)))
        } else {
            None
        };
        if picked.is_some() && self.keep_thread_overlays() {
            return Some(Overlay::Thread(s));
        }
        self.forget_closed_thread(&s.bot, &s.thread);
        if let Some((id, pending, conversation)) = picked {
            self.overlays.clear();
            if let Some(conversation) = conversation {
                self.open_conversation(&conversation);
            } else {
                self.show_chat(&s.bot, (!pending).then(|| id.to_owned()));
            }
        }
        None
    }

    /// A key while the thread's composer has the keys.
    fn thread_typing(&mut self, s: &mut ThreadSheet, k: KeyEvent) {
        let newline = k.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT);
        match k.code {
            KeyCode::Esc => s.typing = false,
            KeyCode::Enter if newline => s.draft.insert("\n"),
            KeyCode::Char('j') if ctrl(k) => s.draft.insert("\n"),
            KeyCode::Enter if k.kind == crossterm::event::KeyEventKind::Press => self.send_to_thread(s),
            KeyCode::Enter => {}
            KeyCode::Backspace if s.draft.text.is_empty() => {
                if s.files.pop().is_none() {
                    s.uploaded.pop();
                }
                if let Some(sent) = &mut s.sending {
                    sent.returned_files = sent.returned_files.min(s.files.len());
                }
            }
            // ↑ in an empty box brings back the thread's last queued message, as `E` does; again, the one before.
            KeyCode::Up
                if (s.draft.text.is_empty() || s.recalled.as_deref() == Some(s.draft.text.as_str()))
                    && self.recalls_queued()
                    && !self.thread_entries.queued(&s.thread).is_empty() =>
            {
                self.on_thread_recall(s);
            }
            _ => {
                s.draft.key(k);
            }
        }
        if !s.has_draft() && s.sending.is_none() {
            s.recalls.clear();
        }
    }

    pub(in crate::tui) fn thread_key(&mut self, mut s: ThreadSheet, k: KeyEvent) -> Option<Overlay> {
        if s.typing {
            self.thread_typing(&mut s, k);
            return Some(Overlay::Thread(s));
        }
        let task = s.task(self);
        let talks = task.is_some_and(|task| task.talk);
        let can_edit = s.can_edit(task);
        let connected = self
            .confirmed_thread_connection()
            .is_some_and(|connection| self.send_receipts.thread_read_connection() == Some(connection));
        if (connected || matches!(k.code, KeyCode::Char('o' | 'f'))) && self.thread_card_key(&mut s, k, talks) {
            return Some(Overlay::Thread(s));
        }
        let task = s.task(self);
        let links = self.thread_links(&s);
        match k.code {
            KeyCode::Char('V') if k.kind == crossterm::event::KeyEventKind::Press => {
                let review = self.open_moved_thread_draft(&s);
                self.overlays.push(Overlay::Thread(s));
                self.overlays.extend(review.map(Overlay::MovedThreadDraft));
                return None;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                s.link = None;
                s.step_pick(self, k.code == KeyCode::Tab);
            }
            // `l`: the heading's next link, round again after the last.
            KeyCode::Char('l') if !links.is_empty() => {
                s.pick = None;
                s.link = Some(s.link.map_or(0, |at| (at + 1) % links.len()));
            }
            KeyCode::Enter if s.link.is_some() => {
                if let Some(link) = s.link.and_then(|at| links.get(at)) {
                    let bot = s.bot.clone();
                    s.link = None;
                    self.overlays.push(Overlay::Thread(s));
                    self.open_plan_thread(&bot, &link.task);
                    return None;
                }
                s.link = None;
            }
            KeyCode::Esc if s.link.is_some() => s.link = None,
            // `P`: a plan thread's plan, over it.
            KeyCode::Char('P') if task.is_some_and(WorkTask::is_plan) => {
                if task.as_ref().is_some_and(|t| t.plan_doc.is_some()) {
                    let (bot, plan) = (s.bot.clone(), s.task.clone());
                    self.overlays.push(Overlay::Thread(s));
                    self.open_plan(&bot, &plan);
                    return None;
                }
                self.flash("No plan saved yet");
            }
            KeyCode::Enter if s.pick.is_some() => {
                let entry = s.pick.clone();
                return self.close_thread(s, entry);
            }
            KeyCode::Esc if s.pick.is_some() => s.pick = None,
            // `C`: its agent's sign-in, the picked one, else the newest.
            KeyCode::Char('C') if connected => {
                let request = self.thread_card(&s, |e| e.data["connectionRequest"]["status"] == "pending");
                self.overlays.push(Overlay::Thread(s));
                self.open_connection_of(request.as_ref());
                return None;
            }
            KeyCode::Char('i') | KeyCode::Enter if can_edit => s.typing = true,
            KeyCode::Char('S') => self.on_thread_queued(&s, Queued::SendNow),
            KeyCode::Char('D') => self.on_thread_queued(&s, Queued::Remove),
            KeyCode::Char('E') => self.on_thread_recall(&s),
            KeyCode::Esc | KeyCode::Char('q') => return self.close_thread(s, None),
            KeyCode::Char('T') => s.full = !s.full,
            // `R`: a new name for it, the phones' Rename (`N` denies a card).
            KeyCode::Char('R') => {
                if let Some(task) = task.filter(|_| self.renames()) {
                    let fields = rename_fields(s.bot.clone(), task);
                    self.overlays.push(Overlay::Thread(s));
                    self.overlays.push(Overlay::Fields(Box::new(fields)));
                    return None;
                }
            }
            // `p`: its pull request, in the browser.
            KeyCode::Char('p') => {
                if let Some(pr) = s.pr(s.task(self))
                    && open_browser(&pr.url, &self.url)
                {
                    self.track(Reported::LinkOpened { link: Link::PullRequest });
                }
            }
            // `b`: back to the head of its chain, while it runs on a fallback.
            KeyCode::Char('b') if task.as_ref().is_some_and(|t| t.fallback.is_some()) => {
                self.switch_back(&s.bot, Some(&s.task));
            }
            // `F`: it drops the agent picked for it and follows the bot's.
            KeyCode::Char('F') if task.as_ref().is_some_and(|t| t.pinned) => self.follow_bot(&s.bot, &s.task),
            // `m` / `v` / `c`: its permissions, Fast mode and summarize setting; `U`: the bot's settings again.
            KeyCode::Char(c @ ('m' | 'v' | 'c' | 'U'))
                if let Some(p) = task.as_ref().and_then(|t| self.thread_options_of(t)).cloned() =>
            {
                match c {
                    'm' => self.next_thread_mode(&s.bot, &s.task, &p),
                    'v' => self.toggle_thread_fast(&s.bot, &s.task, &p),
                    'c' => self.next_thread_compaction(&s.bot, &s.task, &p),
                    _ if p.own => self.thread_follows_bot(&s.bot, &s.task),
                    _ => {}
                }
            }
            // `X` on a task that waits for a limit to reset: it doesn't go out again.
            KeyCode::Char('X') if task.as_ref().is_some_and(|t| t.limit_reset().is_some()) => {
                self.cancel_thread_resend(&s.bot, &s.task);
            }
            KeyCode::Char('X') => {
                if let Some(task) = s.task(self).filter(|i| i.status.live()).cloned() {
                    let bot = s.bot.clone();
                    self.overlays.push(Overlay::Thread(s));
                    self.confirm_stop(bot, &task);
                    return None;
                }
            }
            KeyCode::Char('r') if matches!(s.fetched, Fetched::Failed(_)) => {
                s.fetched = Fetched::Loading;
                self.fetch_thread(&s.bot, &s.thread);
            }
            _ => {
                let mut lines = s.scroll.get();
                up_from_end(&mut lines, s.max_scroll.get(), s.page.get(), k);
                s.scroll.set(lines);
            }
        }
        Some(Overlay::Thread(s))
    }
}

/// `R` on a thread: its title in a field of its own.
impl App {
    /// The user may rename a thread here (any, a routine's run too): the host takes `renameWork` (`hello.renameThreads`).
    pub(in crate::tui) fn renames(&self) -> bool {
        self.rename_threads
    }

    /// `bot`'s task `task` took the name `title`: an older thread on its Details page, which no `work` brings again,
    /// takes it as the computer saved it (one line, single spaces).
    pub(in crate::tui) fn retitle_older(&mut self, bot: &str, task: &str, title: &str) {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        for o in &mut self.overlays {
            let Overlay::Details(l) = o else { continue };
            if l.bot == bot
                && let Some(row) = l.older.rows.iter_mut().find(|r| r.id == task)
            {
                row.title.clone_from(&title);
            }
        }
    }
}

pub(super) fn rename_fields(bot: String, task: &WorkTask) -> Fields {
    Fields {
        title: "Rename thread".into(),
        note: String::new(),
        choices: vec![],
        choice: 0,
        inputs: vec![Input {
            name: "title".into(),
            label: "Thread name".into(),
            secret: false,
            required: true,
            multiline: false,
            placeholder: String::new(),
            ed: Editor::with(&task.title),
        }],
        cursor: 0,
        error: None,
        saving: false,
        submit: Submit::RenameThread { bot, task: task.id.clone() },
    }
}

fn restore_parked_draft(
    drafts: &mut HashMap<ThreadDraftKey, ThreadDraft>,
    host: Option<&(String, Option<String>)>,
    sheet: &mut ThreadSheet,
) {
    let key = sheet.draft_key();
    let host = host.map(|(host, computer)| (host.as_str(), computer.as_deref()));
    if drafts.get(&key).is_some_and(|draft| draft.belongs_to(host, &key.thread))
        && let Some(draft) = drafts.remove(&key)
    {
        draft.apply(sheet);
    }
}

/// A recalled message into the thread page's box: its words before the draft, its files with the draft's.
fn refill(s: &mut ThreadSheet, text: &str, files: Vec<Value>) {
    let filled = crate::tui::app::refilled(text, &s.draft.text);
    s.draft = Editor::with(&filled);
    s.recalled = Some(filled);
    s.uploaded.splice(0..0, files);
    s.typing = true;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use axum::{Json, Router, http::StatusCode, routing::post};
    use crossterm::event::{KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::{Terminal, backend::TestBackend};
    use tokio::sync::{mpsc::UnboundedReceiver, oneshot};

    use super::super::super::app::{Click, Field, Focus, Msg, SendReceipts, next_request, recording_host, test_app};
    use super::super::work::tests::{bot_with, key};
    use super::*;

    #[test]
    fn a_thread_page_shows_the_answer_while_its_tasks_pr_is_what_it_was_asked_with() {
        let pull = |n: u64| -> Pull {
            serde_json::from_value(
                json!({"number": n, "url": format!("https://github.com/o/r/pull/{n}"), "state": "open"}),
            )
            .expect("a pull request")
        };
        let mut s = ThreadSheet::new("b".into(), "t".into(), "thread-1".into());
        let mut task = WorkTask::parse(&json!({"id": "t", "status": "done"})).expect("a task");
        assert_eq!(s.pr(Some(&task)), None);
        task.pr = Some(pull(1));
        assert_eq!(s.pr(Some(&task)).map(|p| p.number), Some(1), "no answer yet: the task's");
        s.pr_answer = Some(PrAnswer { asked: Some(pull(1)), pr: Some(pull(2)) });
        assert_eq!(s.pr(Some(&task)).map(|p| p.number), Some(2), "the answer, asked with what the task still has");
        task.pr = Some(pull(3));
        assert_eq!(s.pr(Some(&task)).map(|p| p.number), Some(3), "the task's changed since: a late answer is stale");
        s.pr_answer = Some(PrAnswer { asked: None, pr: Some(pull(4)) });
        assert_eq!(s.pr(None).map(|p| p.number), Some(4), "an older thread, past `work`: only the answer");
    }

    fn thread_entry(seq: i64, rev: i64, text: &str) -> Value {
        json!({"id": format!("t{seq}"), "botId": "thread-1", "seq": seq, "rev": rev, "kind": "agent", "turn": 1,
            "data": {"text": text}})
    }

    fn texts(app: &App) -> Vec<&str> {
        app.thread_entries.of("thread-1").map(Entry::text).collect()
    }

    #[tokio::test]
    async fn a_threads_entries_stay_out_of_the_chat_and_the_higher_rev_wins() {
        let mut app = test_app();
        bot_with(&mut app, &[("1", "working")]);
        for (seq, rev, text) in [(1, 5, "reading"), (2, 6, "half"), (2, 8, "whole")] {
            app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": rev, "thread": "thread-1",
                "entry": thread_entry(seq, rev, text)})));
        }
        assert!(app.entries.is_empty(), "no chat holds them");
        assert!(app.lane("a").is_empty() && app.lane("thread-1").is_empty());
        assert_eq!(texts(&app), ["reading", "whole"]);

        // What `threadEntries` answers joins them: an older copy of a known entry loses, the rest are new. Only its
        // `entries` are read.
        let fetched = json!({"thread": {"id": "thread-1", "title": "Another", "status": "later"},
            "entries": [thread_entry(0, 2, "told"), thread_entry(2, 7, "stale")]});
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(fetched)));
        assert_eq!(texts(&app), ["told", "reading", "whole"]);
    }

    #[tokio::test]
    async fn the_transcript_stays_while_it_is_read_and_says_when_it_cannot_load() {
        let mut app = test_app();
        bot_with(&mut app, &[("1", "working"), ("2", "working")]);
        for thread in ["thread-1", "thread-2"] {
            let mut entry = thread_entry(1, 1, "step");
            entry["botId"] = thread.into();
            app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": 1, "thread": thread, "entry": entry})));
        }
        let first = app.bots["a"].work[0].clone();
        app.open_thread("a", &first);
        let fetched = |app: &App| match app.overlays.last() {
            Some(Overlay::Thread(ThreadSheet { fetched: Fetched::Loading, .. })) => "loading",
            Some(Overlay::Thread(ThreadSheet { fetched: Fetched::Failed(_), .. })) => "failed",
            Some(Overlay::Thread(ThreadSheet { fetched: Fetched::Loaded, .. })) => "loaded",
            _ => "closed",
        };
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Err("the computer is unreachable".into())));
        assert_eq!(fetched(&app), "failed");
        key(&mut app, 'r');
        assert_eq!(fetched(&app), "loading", "r tries again");
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": []}))));
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Err("offline".into())));
        assert_eq!(fetched(&app), "loaded", "a failed reload keeps what it shows");

        // Both end: the one being read keeps its transcript, and its heading reads the box.
        bot_with(&mut app, &[("1", "done"), ("2", "stopped")]);
        assert_eq!(app.thread_entries.of("thread-2").count(), 0);
        assert_eq!(app.thread_entries.of("thread-1").count(), 1);
        key(&mut app, 'X');
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "nothing left to stop");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(app.thread_entries.of("thread-1").count(), 0, "closed: its transcript goes");

        // A waiting task no thread took has no transcript to open.
        bot_with(&mut app, &[("3", "waiting")]);
        let waiting = WorkTask { thread: None, ..app.bots["a"].work[0].clone() };
        app.open_thread("a", &waiting);
        assert!(app.overlays.is_empty());
    }

    /// The open transcript's sheet.
    fn sheet(app: &App) -> &ThreadSheet {
        match app.overlays.last() {
            Some(Overlay::Thread(s)) => s,
            _ => panic!("no transcript is open"),
        }
    }

    fn read_reply(app: &App, thread: &str) -> After {
        After::Sheet(Reply::ThreadEntries {
            bot: "a".into(),
            thread: thread.into(),
            epoch: app.mirror_epoch(),
            connection: app.send_receipts.thread_read_connection().expect("read connection"),
        })
    }

    fn send_reply(app: &App) -> After {
        let request = sheet(app).sending.as_ref().expect("send").request;
        After::Sheet(Reply::ThreadSent {
            request,
            epoch: app.mirror_epoch(),
            connection: app.confirmed_thread_connection(),
        })
    }

    fn hello(app: &mut App) {
        app.on_msg(Msg::Event(json!({"type": "hello", "rev": 0, "catchUp": 0})));
    }

    fn delivery(app: &App) -> Value {
        let sent = sheet(app).sending.as_ref().expect("send");
        json!({"entry": {"id": "sent", "botId": sent.thread, "seq": 1, "rev": 1, "kind": "user", "turn": 1,
            "data": {"text": sent.text, "clientNonce": sent.nonce()}}})
    }

    fn stream_thread_entry(app: &mut App, entry: &Value) {
        app.on_msg(Msg::Event(
            json!({"type": "threadEntry", "thread": entry["botId"], "rev": entry["rev"], "entry": entry}),
        ));
    }

    fn reply_and_stream(app: &mut App, reply: After, result: Result<Value, String>) {
        let entry = result.as_ref().ok().map(|value| value["entry"].clone());
        app.on_msg(Msg::Reply(reply, result));
        if let Some(entry) = entry {
            stream_thread_entry(app, &entry);
        }
    }

    fn deliver_thread_send(app: &mut App) {
        let reply = send_reply(app);
        let sent = delivery(app);
        reply_and_stream(app, reply, Ok(sent));
    }

    fn writable_task() -> Msg {
        Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": [
            {"id": "1", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}
        ]}}))
    }

    fn move_task(app: &mut App) {
        let Msg::Event(mut moved) = writable_task() else { unreachable!() };
        moved["bot"]["work"][0]["thread"] = "thread-2".into();
        app.on_msg(Msg::Event(moved));
        assert_eq!(sheet(app).thread, "thread-2");
    }

    fn open_draft(app: &mut App, text: &str, file: PathBuf) {
        app.on_msg(writable_task());
        let mut thread = ThreadSheet::new("a".into(), "1".into(), "thread-1".into());
        thread.typing = true;
        thread.draft = Editor::with(text);
        thread.files.push(file);
        app.overlays.push(Overlay::Thread(thread));
    }

    fn open_pending_file_send(app: &mut App, file: PathBuf) {
        open_draft(app, "", file);
        let Some(Overlay::Thread(thread)) = app.overlays.last_mut() else { panic!("no thread") };
        thread.typing = false;
        thread.sending = Some(Box::new(ThreadSend {
            text: String::new(),
            files: std::mem::take(&mut thread.files),
            returned_files: 0,
            uploaded: Vec::new(),
            nonce: "fixture-nonce".into(),
            thread: thread.thread.clone(),
            request: Uuid::nil(),
            receipt: None,
            removed_on: None,
            fresh_nonce: None,
            recalls: 0,
            task: Some(tokio::spawn(std::future::pending::<()>()).abort_handle()),
        }));
    }

    fn append_file(app: &mut App, file: PathBuf) {
        let Some(Overlay::Thread(thread)) = app.overlays.last_mut() else { panic!("thread is open") };
        thread.files.push(file);
    }

    #[tokio::test]
    async fn a_preceding_history_row_confirms_only_the_requested_queue_removal() {
        let mut app = test_app();
        let receipts = SendReceipts::default();
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 0, connection, send_receipts: receipts });
        hello(&mut app);
        app.on_msg(writable_task());
        let queued = |id, seq| {
            json!({"id": id, "botId": "thread-1", "seq": seq, "rev": seq, "kind": "user",
                "data": {"status": "queued"}})
        };
        stream_thread_entry(&mut app, &queued("removed", 2));
        stream_thread_entry(&mut app, &queued("untouched", 3));

        let previous = thread_entry(1, 1, "previous");
        let mut wrong_thread = previous.clone();
        wrong_thread["botId"] = "another-thread".into();
        let mut malformed = previous.clone();
        malformed["data"] = Value::Null;
        for reply in [
            Ok(json!({"entries": [queued("not-the-target", 2)]})),
            Ok(json!({"entries": [wrong_thread]})),
            Ok(json!({"entries": [malformed]})),
            Ok(json!({"entries": [queued("untouched", 3)]})),
            Err("timed out".to_owned()),
        ] {
            app.reconcile_thread_removal("thread-1", "removed", (2, 2), connection, 2, &reply);
            assert_eq!(app.thread_entries.queued("thread-1").len(), 2);
        }
        let Msg::Event(mut task) = writable_task() else { unreachable!() };
        task["bot"]["work"][0]["talk"] = false.into();
        app.on_msg(Msg::Event(task));
        assert!(!app.task_of("a", "1").unwrap().talk);
        let request = Uuid::new_v4();
        app.thread_entries.removals.insert(
            "removed".into(),
            PendingThreadRemoval {
                bot: "a".into(),
                task: "1".into(),
                thread: "thread-1".into(),
                seq: 2,
                rev: 2,
                epoch: app.mirror_epoch(),
                connection,
                check: Some((request, 2)),
            },
        );
        assert!(app.thread_removal_checked("thread-1", request, &Ok(json!({"entries": [previous]}))));

        let ids = app.thread_entries.queued("thread-1").into_iter().map(|row| row.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids, ["untouched"]);
        stream_thread_entry(&mut app, &queued("removed", 2));
        assert_eq!(app.thread_entries.queued("thread-1").len(), 1, "the stale row cannot come back");
        let mut live = queued("removed", 2);
        live["rev"] = 4.into();
        stream_thread_entry(&mut app, &live);
        assert_eq!(app.thread_entries.queued("thread-1")[0].rev, Some(4), "a newer live row still wins");
    }

    #[tokio::test]
    async fn a_reordered_thread_removal_is_checked_again_until_it_settles() {
        let mut app = test_app();
        let receipts = SendReceipts::default();
        let connect = |app: &mut App, rev| {
            let (connection, _) = receipts.begin_request();
            app.on_msg(Msg::Connected { since: rev, connection, send_receipts: receipts.clone() });
            app.on_msg(Msg::Event(json!({"type": "hello", "hostId": "host", "rev": rev, "catchUp": 0})));
        };
        let queued = |rev| {
            json!({"id": "asked", "botId": "thread-1", "seq": 2, "rev": rev, "kind": "user",
                "data": {"status": "queued"}})
        };
        connect(&mut app, 0);
        app.on_msg(writable_task());
        stream_thread_entry(&mut app, &queued(2));
        app.thread_entries.removals.insert(
            "asked".into(),
            PendingThreadRemoval {
                bot: "a".into(),
                task: "1".into(),
                thread: "thread-1".into(),
                seq: 2,
                rev: 2,
                epoch: app.mirror_epoch(),
                connection: app.mirror_connection(),
                check: None,
            },
        );
        for rev in [2, 3] {
            connect(&mut app, rev);
            let request = app.thread_entries.removals["asked"].check.unwrap().0;
            assert!(app.thread_removal_checked("thread-1", request, &Ok(json!({"entries": [queued(rev)]}))));
            assert_eq!(app.thread_entries.queued("thread-1")[0].rev, Some(rev));
            assert!(app.thread_entries.removals.contains_key("asked"), "the bot can still remove it");
        }
        stream_thread_entry(&mut app, &queued(4));
        app.client.rev.store(5, Ordering::Relaxed);
        connect(&mut app, 5);
        app.client.rev.store(6, Ordering::Relaxed);
        let request = app.thread_entries.removals["asked"].check.unwrap().0;
        assert!(app.thread_removal_checked("thread-1", request, &Ok(json!({"entries": []}))));
        assert!(app.thread_entries.queued("thread-1").is_empty());
        connect(&mut app, 5);
        assert!(app.thread_entries.removals["asked"].check.is_none(), "a hidden row needs no new read");
        stream_thread_entry(&mut app, &queued(5));
        assert!(app.thread_entries.queued("thread-1").is_empty());
        stream_thread_entry(&mut app, &queued(6));
        assert_eq!(app.thread_entries.queued("thread-1")[0].rev, Some(6));
        let mut sent = queued(7);
        sent["data"]["status"] = "sent".into();
        stream_thread_entry(&mut app, &sent);
        assert!(app.thread_entries.removals.is_empty());
    }

    #[tokio::test]
    async fn an_exact_thread_removal_read_preserves_a_later_revision() {
        let mut app = test_app();
        let receipts = SendReceipts::default();
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 0, connection, send_receipts: receipts });
        hello(&mut app);
        app.on_msg(writable_task());
        let row = |rev, status| {
            json!({"id": "asked", "botId": "thread-1", "seq": 2, "rev": rev, "kind": "user",
            "data": {"status": status}})
        };
        stream_thread_entry(&mut app, &row(3, "queued"));
        for answer in [json!({"entries": []}), json!({"entries": [row(2, "cancelled")]})] {
            app.reconcile_thread_removal("thread-1", "asked", (2, 2), connection, 2, &Ok(answer));
            assert_eq!(app.thread_entries.queued("thread-1")[0].rev, Some(3));
        }
        let cancelled = Ok(json!({"entries": [row(4, "cancelled")]}));
        app.reconcile_thread_removal("thread-1", "asked", (2, 2), connection, 2, &cancelled);
        assert!(app.thread_entries.queued("thread-1").is_empty());
        assert_eq!(app.thread_entries.of("thread-1").next().unwrap().rev, Some(4));
    }

    fn send_across_reconnect(app: &mut App, added: Option<PathBuf>) -> Value {
        let receipts = SendReceipts::default();
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 30, connection, send_receipts: receipts.clone() });
        hello(app);
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let reply = send_reply(app);
        let delivered = delivery(app);
        if let Some(file) = added {
            append_file(app, file);
        }

        receipts.invalidate_connection();
        app.on_msg(Msg::Disconnected { since: 30 });
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 30, connection, send_receipts: receipts });
        app.on_msg(Msg::Reply(reply, Ok(delivered.clone())));
        hello(app);
        delivered
    }

    #[tokio::test]
    async fn thread_history_confirmation_clears_the_sent_text_and_leaves_new_files() {
        let original = PathBuf::from("original.txt");
        let added = PathBuf::from("added.txt");
        for edited in [false, true] {
            let mut app = test_app();
            open_draft(&mut app, "sent text", original.clone());
            let delivered = send_across_reconnect(&mut app, Some(added.clone()));
            assert_eq!(sheet(&app).files, [original.clone(), added.clone()]);
            if edited {
                app.on_paste(" plus edits");
            }
            app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [delivered["entry"]]}))));

            let draft = sheet(&app);
            assert!(draft.sending.is_none(), "the current history confirmed delivery");
            assert_eq!(
                (draft.draft.text.as_str(), draft.files.as_slice()),
                (if edited { "sent text plus edits" } else { "" }, std::slice::from_ref(&added)),
            );
        }
    }

    #[tokio::test]
    async fn a_thread_receipt_ahead_of_the_stream_keeps_files_until_the_same_row_arrives() {
        let mut app = test_app();
        hello(&mut app);
        let file = PathBuf::from("as-yet-unsent.txt");
        open_draft(&mut app, "", file.clone());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let reply = send_reply(&app);
        let sent = delivery(&app);
        app.on_msg(Msg::Reply(reply, Ok(sent.clone())));
        let request = sheet(&app).sending.as_ref().unwrap().request;
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [sent["entry"]]}))));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).sending.as_ref().unwrap().request, request);
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
        let mut other = sent["entry"].clone();
        other["data"]["clientNonce"] = "a different send".into();
        stream_thread_entry(&mut app, &other);
        assert!(sheet(&app).sending.is_some());
        stream_thread_entry(&mut app, &sent["entry"]);
        assert!(sheet(&app).sending.is_none() && sheet(&app).files.is_empty());
    }

    fn queued_delivery(app: &App) -> Value {
        let mut row = delivery(app)["entry"].clone();
        row["data"]["status"] = "queued".into();
        row
    }

    fn recalled_tombstone(row: &Value, rev: i64) -> Value {
        let mut row = row.clone();
        row["rev"] = rev.into();
        row["data"]["status"] = "cancelled".into();
        row["data"]["removed"] = true.into();
        row["data"]["recalled"] = 1_710_000_000_000_i64.into();
        row
    }

    async fn edit_waiting_thread_message(
        app: &mut App,
        replies: &mut UnboundedReceiver<Msg>,
        requests: &mut UnboundedReceiver<String>,
        entry: &str,
    ) -> After {
        app.on_key(KeyEvent::from(KeyCode::Esc));
        key(app, 'E');
        thread_recall_reply(replies, requests, entry, true).await
    }

    async fn thread_recall_reply(
        replies: &mut UnboundedReceiver<Msg>,
        requests: &mut UnboundedReceiver<String>,
        entry: &str,
        draft_merged: bool,
    ) -> After {
        let request = next_request(requests).await;
        let (headers, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("POST /api/recallQueuedForEdit "));
        assert!(headers.to_ascii_lowercase().contains("authorization: bearer test"));
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            json!({"botId": "a", "taskId": "1", "expectedThreadId": "thread-1", "entryId": entry,
                "via": "key", "draftMerged": draft_merged}),
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(reply) = replies.recv().await {
                if let Msg::Reply(after @ After::Recalled(..), _) = reply {
                    return after;
                }
            }
            panic!("guarded recall did not answer");
        })
        .await
        .expect("guarded recall answered")
    }

    #[tokio::test]
    async fn a_refused_thread_edit_keeps_the_queue_and_draft() {
        for (status, error, hint) in [
            (StatusCode::NOT_FOUND, "unknown method", crate::tui::net::UPDATE_FOR_THREAD_WRITE),
            (StatusCode::BAD_REQUEST, "The task changed threads.", "The task changed threads."),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (asked, mut requests) = tokio::sync::mpsc::unbounded_channel();
            let router = Router::new().route(
                "/api/{method}",
                post(move |axum::extract::Path(method): axum::extract::Path<String>, Json(body): Json<Value>| {
                    asked.send((method, body)).unwrap();
                    async move { (status, Json(json!({"error": error}))) }
                }),
            );
            tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
            let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
            let mut app = App::new(test_app().client, tx, url.clone());
            hello(&mut app);
            app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.63.0"}))));
            let file = PathBuf::from("draft.txt");
            open_draft(&mut app, "unrelated draft", file.clone());
            stream_thread_entry(
                &mut app,
                &json!({"id": "q", "botId": "thread-1", "seq": 1, "rev": 1,
                "kind": "user", "data": {"text": "queued text", "status": "queued"}}),
            );
            app.client = crate::tui::net::Client::new(&url, Some("test"));
            app.on_key(KeyEvent::from(KeyCode::Esc));
            key(&mut app, 'E');
            let (method, body) = tokio::time::timeout(Duration::from_secs(5), requests.recv()).await.unwrap().unwrap();
            assert_eq!(method, "recallQueuedForEdit");
            assert_eq!(
                body,
                json!({"botId": "a", "taskId": "1", "expectedThreadId": "thread-1", "entryId": "q",
                    "via": "key", "draftMerged": true})
            );
            let reply = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let reply = replies.recv().await.unwrap();
                    if matches!(&reply, Msg::Reply(After::Recalled(..), _)) {
                        break reply;
                    }
                }
            })
            .await
            .unwrap();
            app.on_msg(reply);
            assert_eq!(app.hint.as_ref().unwrap().0, hint);
            assert_eq!(app.thread_entries.queued("thread-1").len(), 1);
            assert_eq!(sheet(&app).draft.text, "unrelated draft");
            assert_eq!(sheet(&app).files, [file]);
            assert!(sheet(&app).recalls.is_empty());
            assert!(app.answering.is_empty());
            assert!(requests.try_recv().is_err());
        }
    }

    #[tokio::test]
    async fn a_fresh_thread_edit_guards_new_uploads_and_sends_recalled_files_by_id() {
        let (url, mut requests) = recording_host().await;
        let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(test_app().client, tx, url.clone());
        hello(&mut app);
        app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.63.0"}))));
        let file = std::env::temp_dir().join(format!("codync-thread-{}.txt", Uuid::new_v4()));
        tokio::fs::write(&file, b"draft file").await.unwrap();
        open_draft(&mut app, "draft", file.clone());
        stream_thread_entry(
            &mut app,
            &json!({"id": "q", "botId": "thread-1", "seq": 1, "rev": 1,
            "kind": "user", "data": {"text": "queued text", "status": "queued"}}),
        );
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        let recall = edit_waiting_thread_message(&mut app, &mut replies, &mut requests, "q").await;
        let uploaded = json!({"id": "recalled-upload", "name": "queued.png"});
        app.on_msg(Msg::Reply(recall, Ok(json!({"text": "queued text", "attachments": [uploaded]}))));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let upload = next_request(&mut requests).await;
        assert!(upload.starts_with("POST /api/uploadToExpectedThread "));
        let body: Value = serde_json::from_str(upload.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["expectedThreadId"], "thread-1");
        let sent = next_request(&mut requests).await;
        assert!(sent.starts_with("POST /api/sendToExpectedThread "));
        let sent: Value = serde_json::from_str(sent.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(sent["expectedThreadId"], "thread-1");
        assert_eq!(sent["text"], "queued text\n\ndraft");
        assert_eq!(sent["attachments"], json!(["recalled-upload", body["uploadId"]]));
        assert_eq!(sent["clientNonce"], sheet(&app).sending.as_ref().unwrap().nonce());
        let reply = send_reply(&app);
        let mut entry = delivery(&app);
        entry["entry"]["seq"] = 2.into();
        entry["entry"]["rev"] = 2.into();
        reply_and_stream(&mut app, reply, Ok(entry));
        assert!(sheet(&app).draft.text.is_empty() && sheet(&app).files.is_empty());
        tokio::fs::remove_file(file).await.unwrap();
    }

    #[tokio::test]
    async fn editing_the_pending_thread_send_refills_it_once_in_either_order() {
        let file = PathBuf::from("original.txt");
        let reused = json!({"id": "already-uploaded", "name": "reused.png"});
        let uploaded = json!({"id": "original-upload", "name": "original.txt"});
        for tombstone_first in [false, true] {
            for edited in [false, true] {
                let (url, mut requests) = recording_host().await;
                let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
                let mut app = App::new(test_app().client, tx, url.clone());
                hello(&mut app);
                app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.59.1"}))));
                open_draft(&mut app, "sent text", file.clone());
                let Some(Overlay::Thread(s)) = app.overlays.last_mut() else { panic!("thread is open") };
                s.uploaded.push(reused.clone());
                app.on_key(KeyEvent::from(KeyCode::Enter));
                let send = send_reply(&app);
                let row = queued_delivery(&app);
                app.on_msg(Msg::Reply(send.clone(), Ok(json!({"entry": row}))));
                app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [row]}))));
                stream_thread_entry(&mut app, &recalled_tombstone(&row, 1));
                assert_eq!(app.thread_entries.queued("thread-1")[0].id, "sent");
                assert_eq!(sheet(&app).draft.text, "sent text");
                assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
                assert!(sheet(&app).sending.as_ref().unwrap().receipt.is_some());

                if !tombstone_first {
                    let receipts = app.send_receipts.clone();
                    receipts.invalidate_connection();
                    app.on_msg(Msg::Disconnected { since: 0 });
                    let (connection, _) = receipts.begin_request();
                    app.on_msg(Msg::Connected { since: 0, connection, send_receipts: receipts });
                    app.on_msg(Msg::ReplayStarted);
                    app.on_msg(Msg::Event(json!({"type": "hello", "rev": 1, "catchUp": 1})));
                    app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.59.1"}))));
                    assert_eq!(app.confirmed_thread_connection(), None);
                    assert_eq!(app.thread_entries.queued("thread-1")[0].id, "sent", "the held row is editable");
                }
                app.client = crate::tui::net::Client::new(&url, Some("test"));
                let recall = edit_waiting_thread_message(&mut app, &mut replies, &mut requests, "sent").await;
                let gone = recalled_tombstone(&row, 2);
                if edited {
                    key(&mut app, 'i');
                    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
                    app.on_paste("new draft");
                    append_file(&mut app, file.clone());
                }
                if tombstone_first {
                    stream_thread_entry(&mut app, &gone);
                    assert!(sheet(&app).sending.is_none());
                    assert_eq!(sheet(&app).has_draft(), edited, "only the retained send copy is gone");
                }
                let answer = json!({"text": "sent text", "attachments": [reused, uploaded]});
                app.on_msg(Msg::Reply(recall.clone(), Ok(answer.clone())));
                app.on_msg(Msg::Reply(recall, Ok(answer)));
                let report = next_request(&mut requests).await;
                let (headers, body) = report.split_once("\r\n\r\n").unwrap();
                assert!(headers.starts_with("POST /api/track "));
                assert_eq!(
                    serde_json::from_str::<Value>(body).unwrap(),
                    json!({"event": "thread_recall_settled_pending_send", "app": "tui"})
                );
                assert!(requests.try_recv().is_err(), "the duplicate Edit answer does not track twice");
                assert!(sheet(&app).sending.is_none(), "success settles the pending send without waiting for SSE");
                if !tombstone_first {
                    app.on_msg(writable_task());
                    app.on_msg(Msg::ReplayComplete);
                }
                stream_thread_entry(&mut app, &gone);
                stream_thread_entry(&mut app, &row);
                app.on_msg(Msg::Reply(send, Ok(json!({"entry": row}))));
                assert!(app.thread_entries.queued("thread-1").is_empty());
                let draft = sheet(&app);
                assert_eq!(draft.draft.text, if edited { "sent text\n\nnew draft" } else { "sent text" });
                assert_eq!(draft.uploaded, [reused.clone(), uploaded.clone()]);
                assert_eq!(draft.files.len(), usize::from(edited));
                if edited {
                    assert_eq!(draft.files[0], file, "a newly attached file at the same path stays");
                }
            }
        }
    }

    async fn pending_thread_edit() -> (App, After, Value) {
        let (url, mut requests) = recording_host().await;
        let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(test_app().client, tx, url.clone());
        hello(&mut app);
        app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.59.1"}))));
        open_draft(&mut app, "sent text", "original.txt".into());
        let Some(Overlay::Thread(s)) = app.overlays.last_mut() else { panic!("thread is open") };
        s.uploaded.push(json!({"id": "reused-upload"}));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let row = queued_delivery(&app);
        app.on_msg(Msg::Reply(send_reply(&app), Ok(json!({"entry": row}))));
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [row]}))));
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        let recall = edit_waiting_thread_message(&mut app, &mut replies, &mut requests, "sent").await;
        (app, recall, row)
    }

    #[tokio::test]
    async fn losing_the_thread_edit_reply_keeps_the_pending_send_recoverable() {
        for removal_first in [true, false] {
            let (mut app, recall, row) = pending_thread_edit().await;
            let gone = recalled_tombstone(&row, 2);
            if removal_first {
                stream_thread_entry(&mut app, &gone);
            }
            app.on_msg(Msg::Reply(recall, Err("Edit reply lost".into())));
            if !removal_first {
                stream_thread_entry(&mut app, &gone);
            }
            assert!(app.thread_entries.queued("thread-1").is_empty());
            let draft = sheet(&app);
            assert_eq!(draft.draft.text, "sent text", "an unconfirmed Edit must not erase the local copy");
            assert_eq!(draft.files, [PathBuf::from("original.txt")]);
            assert_eq!(draft.uploaded, [json!({"id": "reused-upload"})]);
            assert!(draft.recalled.is_none(), "keeping a copy does not confirm our Edit");
        }
    }

    #[tokio::test]
    async fn a_lost_edit_with_a_newer_send_recovers_only_in_its_original_thread() {
        let (mut app, recall, row) = pending_thread_edit().await;
        let mut gone = recalled_tombstone(&row, 2);
        let uploaded = json!([{"id": "reused-upload"}, {"id": "original-upload"}]);
        gone["data"]["attachments"] = uploaded.clone();
        stream_thread_entry(&mut app, &gone);
        let original = app.bots["a"].work[0].clone();
        move_task(&mut app);
        key(&mut app, 'i');
        app.on_paste("newer send");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let newer = sheet(&app).sending.as_ref().unwrap().request;
        app.on_msg(Msg::Reply(recall, Err("Edit reply lost".into())));
        assert_eq!(sheet(&app).draft.text, "newer send");
        assert_eq!(sheet(&app).sending.as_ref().unwrap().request, newer);
        assert_eq!(sheet(&app).uploaded, [] as [Value; 0]);

        app.open_thread("a", &original);
        assert_eq!(sheet(&app).thread, "thread-1");
        assert_eq!(sheet(&app).draft.text, "sent text");
        assert_eq!(sheet(&app).uploaded, uploaded.as_array().unwrap().as_slice());
        assert!(sheet(&app).recalled.is_none());
    }

    #[tokio::test]
    async fn a_refusal_after_a_competing_recall_does_not_refill_the_thread() {
        let (mut app, recall, row) = pending_thread_edit().await;
        stream_thread_entry(&mut app, &recalled_tombstone(&row, 2));
        app.on_msg(Msg::Reply(recall, Ok(json!({"refused": "gone"}))));
        assert!(!sheet(&app).has_draft());
        assert!(app.thread_edits.is_empty());
        assert!(app.thread_recalls.is_empty());
    }

    #[tokio::test]
    async fn unqueue_and_snapshot_removals_do_not_confirm_a_local_edit() {
        for snapshot in [false, true] {
            let (mut app, recall, row) = pending_thread_edit().await;
            let mut gone = recalled_tombstone(&row, 2);
            if snapshot {
                app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [gone]}))));
            } else {
                gone["data"].as_object_mut().unwrap().remove("recalled");
                stream_thread_entry(&mut app, &gone);
            }
            app.on_msg(Msg::Reply(recall, Err("Edit reply lost".into())));
            assert!(sheet(&app).sending.is_some());
            assert_eq!(sheet(&app).draft.text, "sent text");
            assert!(sheet(&app).recalled.is_none());
            assert_eq!(app.thread_edits.len(), usize::from(snapshot));
        }
    }

    #[tokio::test]
    async fn editing_another_queued_row_does_not_settle_the_pending_send() {
        let (url, mut requests) = recording_host().await;
        let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(test_app().client, tx, url.clone());
        hello(&mut app);
        app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.59.1"}))));
        let file = PathBuf::from("original.txt");
        open_draft(&mut app, "same text", file.clone());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let row = queued_delivery(&app);
        app.on_msg(Msg::Reply(send_reply(&app), Ok(json!({"entry": row}))));
        let mut other = row.clone();
        other["id"] = "other".into();
        other["rev"] = 2.into();
        other["seq"] = 2.into();
        other["data"]["clientNonce"] = "other-nonce".into();
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [row, other]}))));
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        let recall = edit_waiting_thread_message(&mut app, &mut replies, &mut requests, "other").await;

        stream_thread_entry(&mut app, &recalled_tombstone(&other, 3));
        app.on_msg(Msg::Reply(recall, Ok(json!({"text": "same text", "attachments": [{"id": "other-upload"}]}))));
        assert!(sheet(&app).sending.is_some(), "matching text is not matching send identity");
        assert_eq!(sheet(&app).draft.text, "same text\n\nsame text");
        assert_eq!(sheet(&app).files, [file]);
        assert_eq!(sheet(&app).uploaded, [json!({"id": "other-upload"})]);
    }

    #[tokio::test]
    async fn only_a_newer_recall_of_the_matching_thread_send_settles_it() {
        let mut app = test_app();
        hello(&mut app);
        let file = PathBuf::from("original.txt");
        open_draft(&mut app, "sent text", file.clone());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let row = queued_delivery(&app);
        app.on_msg(Msg::Reply(send_reply(&app), Ok(json!({"entry": row}))));
        let stale = recalled_tombstone(&row, 1);
        stream_thread_entry(&mut app, &stale);
        assert!(sheet(&app).sending.is_some(), "the receipt is newer than or equal to this tombstone");

        let mut wrong_thread = recalled_tombstone(&row, 3);
        wrong_thread["botId"] = "thread-2".into();
        stream_thread_entry(&mut app, &wrong_thread);
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "thread": "thread-1", "entry": wrong_thread})));
        assert!(sheet(&app).sending.is_some());

        let mut wrong_nonce = recalled_tombstone(&row, 4);
        wrong_nonce["data"]["clientNonce"] = "wrong-nonce".into();
        stream_thread_entry(&mut app, &wrong_nonce);
        assert!(sheet(&app).sending.is_some());
        assert_eq!(sheet(&app).draft.text, "sent text");
        assert_eq!(sheet(&app).files, [file]);
        stream_thread_entry(&mut app, &recalled_tombstone(&row, 5));
        assert!(sheet(&app).sending.is_none());
        assert!(!sheet(&app).has_draft(), "a recall from another device doesn't refill this composer");
    }

    #[tokio::test]
    async fn a_send_retry_reply_with_a_recalled_tombstone_does_not_restore_the_draft() {
        let mut app = test_app();
        hello(&mut app);
        open_draft(&mut app, "sent text", "original.txt".into());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let row = queued_delivery(&app);
        app.on_msg(Msg::Reply(send_reply(&app), Err("send reply lost".into())));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(queued_delivery(&app), row, "the retry checks the same nonce");
        app.on_msg(Msg::Reply(send_reply(&app), Ok(json!({"entry": recalled_tombstone(&row, 2)}))));
        assert!(sheet(&app).sending.is_none());
        assert!(!sheet(&app).has_draft());
    }

    #[tokio::test]
    async fn a_retried_thread_send_without_a_second_event_checks_history_after_the_stream_catches_up() {
        let (url, mut requests) = recording_host().await;
        let mut app = test_app();
        hello(&mut app);
        open_pending_file_send(&mut app, PathBuf::from("retry.txt"));
        let reply = send_reply(&app);
        let sent = delivery(&app);
        app.on_msg(Msg::Reply(reply, Ok(sent.clone())));
        let request = sheet(&app).sending.as_ref().unwrap().request;
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        app.check_streamed_thread_sends();
        assert!(requests.try_recv().is_err());
        app.client.rev.store(1, Ordering::Relaxed);
        app.check_streamed_thread_sends();
        assert!(next_request(&mut requests).await.starts_with("POST /api/history "));
        let checked = After::Sheet(Reply::ThreadSendChecked { request, epoch: app.mirror_epoch(), connection: 0 });
        app.on_msg(Msg::Reply(checked, Ok(json!({"entries": [sent["entry"]]}))));
        assert!(sheet(&app).sending.is_none() && sheet(&app).files.is_empty());
    }

    #[tokio::test]
    async fn a_retried_thread_send_can_finish_on_a_quiet_stream() {
        let (url, mut requests) = recording_host().await;
        let mut app = test_app();
        app.online = true;
        hello(&mut app);
        open_pending_file_send(&mut app, PathBuf::from("retry.txt"));
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "status": "idle", "work": [
            {"id": "1", "title": "Fix login", "status": "done", "thread": "thread-1", "talk": true}
        ]}})));
        let reply = send_reply(&app);
        let sent = delivery(&app);
        app.on_msg(Msg::Reply(reply, Ok(sent.clone())));
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [sent["entry"]]}))));
        let request = sheet(&app).sending.as_ref().unwrap().request;
        app.client = crate::tui::net::Client::new(&url, Some("test"));

        app.tick();
        assert!(!app.animating(), "the online TUI stays idle during the stream grace period");
        tokio::time::sleep(SEND_EVENT_GRACE).await;
        assert!(app.animating(), "the due receipt must wake the TUI without input or another stream event");
        app.tick();
        assert!(next_request(&mut requests).await.starts_with("POST /api/history "));
        assert!(!app.animating(), "the history reply will wake the TUI");
        let checked = After::Sheet(Reply::ThreadSendChecked { request, epoch: app.mirror_epoch(), connection: 0 });
        app.on_msg(Msg::Reply(checked, Ok(json!({"entries": [sent["entry"]]}))));
        assert!(sheet(&app).sending.is_none() && sheet(&app).files.is_empty());
        assert_eq!(app.client.rev.load(Ordering::Relaxed), 0);
        assert!(!app.animating(), "the confirmed send leaves the TUI idle again");
    }

    #[tokio::test]
    async fn a_thread_retry_names_the_attempt_even_before_the_reconnect_updates_the_task() {
        let (url, mut requests) = recording_host().await;
        let mut app = test_app();
        app.on_msg(writable_task());
        let mut thread = ThreadSheet::new("a".into(), "1".into(), "thread-1".into());
        thread.typing = true;
        thread.draft = Editor::with("sent text");
        app.overlays.push(Overlay::Thread(thread));
        let receipts = SendReceipts::default();
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 30, connection, send_receipts: receipts.clone() });
        hello(&mut app);
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let reply = send_reply(&app);
        let sent = delivery(&app);
        app.on_msg(Msg::Reply(reply, Ok(sent.clone())));

        receipts.invalidate_connection();
        app.on_msg(Msg::Disconnected { since: 30 });
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 30, connection, send_receipts: receipts });
        hello(&mut app);
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let request = next_request(&mut requests).await;
        let (headers, body) = request.split_once("\r\n\r\n").expect("a request");
        assert!(headers.starts_with("POST /api/sendToExpectedThread "));
        let body = serde_json::from_str::<Value>(body).unwrap();
        assert_eq!(body["expectedThreadId"], "thread-1");
        assert_eq!(body["clientNonce"], sent["entry"]["data"]["clientNonce"]);
    }

    #[tokio::test]
    async fn a_retained_thread_draft_retries_with_a_fresh_nonce_only_on_its_removal_connection() {
        let file = std::env::temp_dir().join(format!("codync-thread-{}.txt", Uuid::new_v4()));
        tokio::fs::write(&file, b"draft file").await.unwrap();
        for (streamed, reconnect) in [(false, false), (true, false), (true, true)] {
            let mut app = test_app();
            let receipts = SendReceipts::default();
            let (connection, _) = receipts.begin_request();
            app.on_msg(Msg::Connected { since: 0, connection, send_receipts: receipts.clone() });
            hello(&mut app);
            open_draft(&mut app, "retained text", file.clone());
            app.on_key(KeyEvent::from(KeyCode::Enter));
            let mut reply = send_reply(&app);
            let live = delivery(&app);
            let mut gone = live.clone();
            gone["entry"]["data"]["removed"] = true.into();
            gone["entry"]["rev"] = 2.into();
            if streamed {
                stream_thread_entry(&mut app, &gone["entry"]);
                app.on_msg(Msg::Reply(reply.clone(), Ok(live.clone())));
            } else {
                app.on_msg(Msg::Reply(reply, Err("Send not confirmed".into())));
                app.on_key(KeyEvent::from(KeyCode::Enter));
                assert_eq!(delivery(&app)["entry"]["data"]["clientNonce"], live["entry"]["data"]["clientNonce"]);
                reply = send_reply(&app);
                app.on_msg(Msg::Reply(reply.clone(), Ok(gone)));
            }
            assert_eq!(sheet(&app).draft.text, "retained text");
            assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
            assert!(!sheet(&app).send_in_flight());
            assert_eq!(app.thread_entries.of("thread-1").count(), 0);

            let (url, mut requests) = recording_host().await;
            app.client = crate::tui::net::Client::new(&url, Some("test"));
            app.on_key(KeyEvent::from(KeyCode::Enter));
            if reconnect {
                receipts.invalidate_connection();
            }
            let upload = next_request(&mut requests).await;
            assert!(upload.starts_with("POST /api/uploadToExpectedThread "));
            assert!(upload.contains(r#""expectedThreadId":"thread-1""#));
            let send = next_request(&mut requests).await;
            assert!(send.starts_with("POST /api/sendToExpectedThread "));
            let (_, body) = send.split_once("\r\n\r\n").unwrap();
            let body: Value = serde_json::from_str(body).unwrap();
            assert_eq!(body["expectedThreadId"], "thread-1");
            assert_eq!(body["text"], "retained text");
            assert_eq!(body["attachments"].as_array().unwrap().len(), 1);
            assert_eq!(body["clientNonce"] == live["entry"]["data"]["clientNonce"], reconnect);
            if reconnect {
                continue;
            }
            let mut restored = live.clone();
            restored["entry"]["rev"] = 3.into();
            stream_thread_entry(&mut app, &restored["entry"]);
            app.on_msg(Msg::Reply(reply, Ok(live)));
            assert_eq!(sheet(&app).draft.text, "retained text", "the old nonce or reply cannot settle the retry");
            let mut sent = delivery(&app);
            sent["entry"]["id"] = "replacement".into();
            sent["entry"]["seq"] = 2.into();
            sent["entry"]["rev"] = 4.into();
            stream_thread_entry(&mut app, &sent["entry"]);
            assert!(sheet(&app).sending.is_none());
            assert!(sheet(&app).draft.text.is_empty() && sheet(&app).files.is_empty());
        }
        tokio::fs::remove_file(file).await.unwrap();
    }

    #[tokio::test]
    async fn an_unconfirmed_thread_retry_keeps_its_target_and_nonce_after_the_task_moves() {
        let mut app = test_app();
        hello(&mut app);
        let file = std::env::temp_dir().join(format!("codync-thread-{}.txt", Uuid::new_v4()));
        tokio::fs::write(&file, vec![b'x'; 384 * 1024 + 1]).await.unwrap();
        open_draft(&mut app, "sent text", file.clone());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let original = delivery(&app);
        app.on_msg(Msg::Reply(send_reply(&app), Err("lost response".into())));
        assert!(sheet(&app).sending.as_ref().unwrap().receipt.is_none());
        move_task(&mut app);

        let (url, mut requests) = recording_host().await;
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        for _ in 0..2 {
            let request = next_request(&mut requests).await;
            let (headers, body) = request.split_once("\r\n\r\n").unwrap();
            let body = serde_json::from_str::<Value>(body).unwrap();
            assert_eq!(body["expectedThreadId"], "thread-1");
            assert!(headers.starts_with("POST /api/uploadToExpectedThread "));
        }
        let request = next_request(&mut requests).await;
        let (headers, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("POST /api/sendToExpectedThread "));
        let body = serde_json::from_str::<Value>(body).unwrap();
        assert_eq!(body["expectedThreadId"], "thread-1");
        assert_eq!(body["clientNonce"], original["entry"]["data"]["clientNonce"]);
        assert_eq!(body["attachments"].as_array().unwrap().len(), 1);

        app.on_msg(Msg::Reply(send_reply(&app), Err("changed threads".into())));
        assert_eq!(sheet(&app).draft.text, "sent text");
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
        app.on_paste(" with edits");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        for _ in 0..2 {
            let request = next_request(&mut requests).await;
            assert!(request.starts_with("POST /api/upload "));
            assert!(request.contains(r#""expectedThreadId":"thread-2""#));
        }
        let request = next_request(&mut requests).await;
        let (headers, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with("POST /api/send "));
        let body = serde_json::from_str::<Value>(body).unwrap();
        assert_eq!(body["expectedThreadId"], "thread-2");
        assert_eq!(body["text"], "sent text with edits");
        assert_ne!(body["clientNonce"], original["entry"]["data"]["clientNonce"]);
        tokio::fs::remove_file(file).await.unwrap();
    }

    async fn assert_retry_is_refused(status: StatusCode, reason: &str, hint: &str) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (seen, mut requests) = tokio::sync::mpsc::unbounded_channel();
        let router = Router::new().route(
            "/api/{method}",
            post(move |axum::extract::Path(method): axum::extract::Path<String>, Json(body): Json<Value>| {
                let response = match (method.as_str(), status) {
                    ("track", StatusCode::NOT_FOUND) => (StatusCode::BAD_REQUEST, json!({"error": "unknown event"})),
                    ("track", _) => (StatusCode::OK, json!({})),
                    (_, StatusCode::NOT_FOUND) => (status, json!({"error": "unknown method"})),
                    _ => (status, json!({"error": "The original thread moved."})),
                };
                seen.send(format!("{method}\n{body}")).unwrap();
                async move { (response.0, Json(response.1)) }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let file = std::env::temp_dir().join(format!("codync-thread-{}.txt", Uuid::new_v4()));
        tokio::fs::write(&file, b"draft file").await.unwrap();
        for (files, method, stage) in
            [(vec![], "sendToExpectedThread", "send"), (vec![file.clone()], "uploadToExpectedThread", "upload")]
        {
            let (tx, mut messages) = tokio::sync::mpsc::unbounded_channel();
            let mut app = App::new(test_app().client, tx, url.clone());
            hello(&mut app);
            open_draft(&mut app, "sent text", file.clone());
            let Some(Overlay::Thread(thread)) = app.overlays.last_mut() else { panic!("no thread") };
            thread.files.clone_from(&files);
            app.on_key(KeyEvent::from(KeyCode::Enter));
            app.on_msg(Msg::Reply(send_reply(&app), Err("lost response".into())));
            let nonce = sheet(&app).sending.as_ref().unwrap().nonce.clone();
            app.client = crate::tui::net::Client::new(&url, Some("test"));
            // The sheet still shows the old thread, so its snapshot proves nothing about the host's target.
            app.on_key(KeyEvent::from(KeyCode::Enter));
            let request = next_request(&mut requests).await;
            assert_eq!(request.split_once('\n').unwrap().0, method);
            let refused = tokio::time::timeout(Duration::from_secs(5), messages.recv()).await.unwrap().unwrap();
            app.on_msg(refused);
            let report = next_request(&mut requests).await;
            let (method, body) = report.split_once('\n').unwrap();
            assert_eq!(method, "track");
            assert_eq!(
                serde_json::from_str::<Value>(body).unwrap(),
                json!({"event": "thread_retry_blocked", "app": "tui", "stage": stage, "reason": reason})
            );
            assert!(requests.try_recv().is_err(), "never fall back to an unguarded method");
            assert_eq!(app.hint.as_ref().unwrap().0, hint);
            assert_eq!(sheet(&app).draft.text, "sent text");
            assert_eq!(sheet(&app).files, files);
            assert_eq!(sheet(&app).sending.as_ref().unwrap().nonce, nonce);
            assert!(!sheet(&app).send_in_flight());
        }
        tokio::fs::remove_file(file).await.unwrap();
    }

    #[tokio::test]
    async fn a_legacy_host_refuses_an_unconfirmed_retry_without_losing_the_draft() {
        assert_retry_is_refused(
            StatusCode::NOT_FOUND,
            "unsupported_host",
            "Update the host to retry safely. Your draft was kept.",
        )
        .await;
    }

    #[tokio::test]
    async fn a_host_refusal_counts_once_and_keeps_the_thread_draft() {
        assert_retry_is_refused(StatusCode::BAD_REQUEST, "refused", "The original thread moved.").await;
    }

    #[tokio::test]
    async fn a_reply_from_the_thread_a_legacy_host_actually_wrote_to_still_confirms_delivery() {
        let mut app = test_app();
        hello(&mut app);
        open_draft(&mut app, "sent text", PathBuf::from("original.txt"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let mut delivered = delivery(&app);
        move_task(&mut app);
        delivered["entry"]["botId"] = "thread-2".into();
        app.on_msg(Msg::Reply(send_reply(&app), Ok(delivered.clone())));
        let sent = sheet(&app).sending.as_ref().unwrap();
        assert_eq!(sent.thread, "thread-1", "the receipt does not change the original target");
        assert_eq!(sent.confirmation_thread(), "thread-2");
        stream_thread_entry(&mut app, &delivered["entry"]);
        assert!(sheet(&app).sending.is_none());
        assert!(sheet(&app).draft.text.is_empty() && sheet(&app).files.is_empty());
    }

    #[tokio::test]
    async fn a_moved_thread_checks_the_original_send_before_retrying() {
        let mut app = test_app();
        let file = PathBuf::from("original.txt");
        open_draft(&mut app, "sent text", file.clone());
        let receipts = SendReceipts::default();
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 30, connection, send_receipts: receipts.clone() });
        hello(&mut app);
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let reply = send_reply(&app);
        let delivered = delivery(&app);
        let request_id = sheet(&app).sending.as_ref().unwrap().request;

        receipts.invalidate_connection();
        app.on_msg(Msg::Disconnected { since: 30 });
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 30, connection, send_receipts: receipts });
        hello(&mut app);
        move_task(&mut app);

        let (url, mut requests) = recording_host().await;
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        app.on_msg(Msg::Reply(reply, Ok(delivered.clone())));
        let request = next_request(&mut requests).await;
        let (headers, body) = request.split_once("\r\n\r\n").expect("a request");
        assert!(headers.starts_with("POST /api/history "));
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            json!({"botId": "thread-1", "beforeSeq": 2, "limit": 1})
        );

        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).sending.as_ref().unwrap().request, request_id);
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file));

        let checked =
            After::Sheet(Reply::ThreadSendChecked { request: request_id, epoch: app.mirror_epoch(), connection });
        app.on_msg(Msg::Reply(checked.clone(), Err("unreachable".into())));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(next_request(&mut requests).await.starts_with("POST /api/history "));
        assert_eq!(sheet(&app).sending.as_ref().unwrap().request, request_id);
        app.on_msg(Msg::Reply(checked, Ok(json!({"entries": [delivered["entry"]]}))));
        assert!(sheet(&app).sending.is_none());
        assert!(sheet(&app).draft.text.is_empty() && sheet(&app).files.is_empty());
        assert_eq!(app.thread_entries.of("thread-1").count(), 0);
    }

    #[tokio::test]
    async fn thread_history_confirmation_keeps_a_file_reattached_at_the_same_path() {
        let mut app = test_app();
        let file = PathBuf::from("same.txt");
        open_draft(&mut app, "", file.clone());
        let delivered = send_across_reconnect(&mut app, None);
        app.on_key(KeyEvent::from(KeyCode::Backspace));
        assert_eq!(sheet(&app).files, [] as [PathBuf; 0]);
        append_file(&mut app, file.clone());
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": [delivered["entry"]]}))));
        assert_eq!(sheet(&app).files, &[file]);
        assert!(sheet(&app).sending.is_none());
    }

    #[tokio::test]
    async fn an_unconfirmed_thread_send_keeps_all_files_and_can_retry_its_original_draft() {
        let original = PathBuf::from("original.txt");
        let added = PathBuf::from("added.txt");
        for reattached in [false, true] {
            let mut app = test_app();
            open_draft(&mut app, "sent text", original.clone());
            let delivered = send_across_reconnect(&mut app, Some(added.clone()));
            app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": []}))));
            app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Err("unreachable".into())));
            assert_eq!(sheet(&app).draft.text, "sent text");
            assert_eq!(sheet(&app).files, [original.clone(), added.clone()]);
            assert!(sheet(&app).sending.as_ref().unwrap().task.is_none());

            app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
            app.on_key(KeyEvent::from(KeyCode::Backspace));
            if reattached {
                app.on_key(KeyEvent::from(KeyCode::Backspace));
                append_file(&mut app, original.clone());
            }
            app.on_paste("sent text");
            app.on_key(KeyEvent::from(KeyCode::Enter));
            let retried = sheet(&app).sending.as_ref().unwrap();
            assert_eq!(retried.files, std::slice::from_ref(&original));
            assert!(retried.task.is_some());
            let original_nonce = delivered["entry"]["data"]["clientNonce"].as_str().unwrap();
            assert_eq!(retried.nonce == original_nonce, !reattached, "nonce follows the original attachment");
        }
    }

    #[test]
    fn escape_leaves_the_thread_draft_open_during_recovery() {
        let mut app = test_app();
        let file = PathBuf::from("draft.txt");
        open_draft(&mut app, "in progress", file.clone());
        app.on_msg(Msg::Rewind(SendReceipts::default()));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "Esc only leaves the composer");
        assert!(!sheet(&app).typing);
        assert_eq!(sheet(&app).draft.text, "in progress");
        assert_eq!(sheet(&app).files, &[file]);
    }

    #[tokio::test]
    async fn thread_recovery_keeps_q_in_the_composer_and_defers_enter_until_confirmed() {
        let mut app = test_app();
        let file = PathBuf::from("draft.txt");
        open_draft(&mut app, "draft", file.clone());
        let receipts = SendReceipts::default();
        app.on_msg(Msg::Rewind(receipts.clone()));
        key(&mut app, 'q');
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "q edits the draft");
        assert!(sheet(&app).typing);
        assert_eq!(sheet(&app).draft.text, "draftq");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(sheet(&app).sending.is_none());

        hello(&mut app);
        app.on_msg(writable_task());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(sheet(&app).sending.is_none(), "a bot snapshot alone doesn't confirm the replay");
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
        app.on_msg(Msg::ReplayComplete);
        app.on_key(KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Repeat));
        assert!(sheet(&app).sending.is_none(), "holding Enter does not send the restored draft");
        assert_eq!(sheet(&app).draft.text, "draftq");
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let sent = sheet(&app).sending.as_ref().expect("the restored draft sends");
        assert_eq!(sent.text, "draftq");
        assert_eq!(sent.files, &[file]);
        deliver_thread_send(&mut app);
        assert_eq!(sheet(&app).draft.text, "");

        receipts.invalidate_connection();
        app.on_msg(Msg::Disconnected { since: 30 });
        key(&mut app, 'q');
        assert_eq!(sheet(&app).draft.text, "q", "ordinary reconnect still allows editing");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(!sheet(&app).typing);
        key(&mut app, 'q');
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        key(&mut app, 'd');
        assert!(app.overlays.is_empty(), "q can close a thread after confirming");
    }

    #[tokio::test]
    async fn a_thread_without_its_restored_task_keeps_the_draft_until_discarded() {
        let file = PathBuf::from("draft.txt");
        for (text, typing) in [("draft", true), ("", false)] {
            let mut app = test_app();
            open_draft(&mut app, text, file.clone());
            if !typing {
                app.on_key(KeyEvent::from(KeyCode::Esc));
            }
            app.on_msg(Msg::Rewind(SendReceipts::default()));
            hello(&mut app);
            bot_with(&mut app, &[]);
            app.on_msg(Msg::ReplayComplete);
            assert!(!app.replaying_mirror() && sheet(&app).task(&app).is_none());

            if typing {
                key(&mut app, 'q');
                assert_eq!(sheet(&app).draft.text, "draftq");
                app.on_key(KeyEvent::from(KeyCode::Esc));
            }
            let draft = sheet(&app).draft.text.clone();
            app.on_key(KeyEvent::from(KeyCode::Esc));
            assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
            app.on_key(KeyEvent::from(KeyCode::Esc));
            assert_eq!(sheet(&app).draft.text, draft);
            assert_eq!(sheet(&app).files, std::slice::from_ref(&file));

            key(&mut app, 'i');
            assert!(sheet(&app).typing);
            app.on_key(KeyEvent::from(KeyCode::Enter));
            assert!(sheet(&app).sending.is_none());
            assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
            app.on_key(KeyEvent::from(KeyCode::Esc));
            key(&mut app, 'q');
            key(&mut app, 'd');
            assert!(app.overlays.is_empty());
        }
    }

    #[tokio::test]
    async fn clearing_the_draft_keeps_the_editor_open_without_a_task() {
        for (text, files) in [("x", vec![]), ("", vec![PathBuf::from("draft.txt")])] {
            let mut app = test_app();
            app.on_msg(writable_task());
            app.overlays.push(Overlay::Thread(ThreadSheet {
                draft: Editor::with(text),
                files,
                typing: true,
                ..ThreadSheet::new("a".into(), "1".into(), "thread-1".into())
            }));
            app.on_msg(Msg::Rewind(SendReceipts::default()));
            hello(&mut app);
            bot_with(&mut app, &[]);
            app.on_msg(Msg::ReplayComplete);

            app.on_key(KeyEvent::from(KeyCode::Backspace));
            assert!(sheet(&app).typing && !sheet(&app).has_draft());
            key(&mut app, 'q');
            assert_eq!(sheet(&app).draft.text, "q");
            app.on_key(KeyEvent::from(KeyCode::Enter));
            assert!(sheet(&app).sending.is_none());
            app.on_key(KeyEvent::from(KeyCode::Esc));
            assert!(!sheet(&app).typing);
        }
    }

    #[tokio::test]
    async fn a_thread_send_reply_keeps_the_draft_while_a_new_stream_awaits_hello() {
        for reconnecting in [false, true] {
            let mut app = test_app();
            let receipts = SendReceipts::default();
            let (connection, _) = receipts.begin_request();
            app.on_msg(Msg::Connected { since: 0, connection, send_receipts: receipts.clone() });
            hello(&mut app);

            let file = PathBuf::from("draft.txt");
            let mut thread = ThreadSheet::new("a".into(), "1".into(), "thread-1".into());
            thread.draft.insert("keep this draft");
            thread.sending = Some(Box::new(ThreadSend {
                text: thread.draft.text.clone(),
                files: vec![file.clone()],
                returned_files: 0,
                uploaded: Vec::new(),
                nonce: "same-nonce".into(),
                thread: thread.thread.clone(),
                request: Uuid::new_v4(),
                receipt: None,
                removed_on: None,
                fresh_nonce: None,
                recalls: 0,
                task: Some(tokio::spawn(std::future::pending::<()>()).abort_handle()),
            }));
            app.overlays.push(Overlay::Thread(thread));
            let reply = send_reply(&app);
            let entry = delivery(&app);

            if reconnecting {
                // The stream can start a request before the app consumes the reconnect messages.
                receipts.invalidate_connection();
                receipts.begin_request();
                assert_eq!(receipts.thread_read_connection(), None);
                assert_eq!(app.confirmed_thread_connection(), Some(connection));
            }
            app.on_msg(Msg::Reply(reply, Ok(entry.clone())));
            if !reconnecting {
                assert_eq!(
                    receipts.begin_request().1.other,
                    1,
                    "the reconnect tests this receipt against the restored host"
                );
                assert_eq!(sheet(&app).draft.text, "keep this draft");
                app.on_msg(Msg::Connected { since: 1, connection: connection + 1, send_receipts: receipts.clone() });
                hello(&mut app);
                stream_thread_entry(&mut app, &entry["entry"]);
            }

            let thread = sheet(&app);
            if reconnecting {
                assert_eq!(thread.draft.text, "keep this draft");
                assert_eq!(thread.files, std::slice::from_ref(&file));
                let retry = thread.sending.as_ref().expect("the original send is retryable");
                assert_eq!(retry.nonce, "same-nonce");
                assert!(retry.task.is_none());
            } else {
                assert_eq!(thread.draft.text, "");
                assert_eq!(thread.files, [] as [PathBuf; 0]);
                assert!(thread.sending.is_none());
            }
        }
    }

    #[test]
    fn accepted_thread_reads_contribute_to_the_next_stream_request_sample() {
        let mut app = test_app();
        let receipts = SendReceipts::default();
        let since = 30;
        app.client.rev.store(since, Ordering::Relaxed);
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since, connection, send_receipts: receipts.clone() });
        app.on_msg(Msg::Event(json!({"type": "hello", "rev": since, "catchUp": 0})));
        bot_with(&mut app, &[("1", "working")]);

        receipts.invalidate_connection();
        app.on_msg(Msg::Disconnected { since });
        let offline = receipts.thread_read_connection().expect("read while disconnected");
        let rows = json!({"entries": [thread_entry(1, 31, "edited offline"), thread_entry(2, 32, "added offline")]});
        app.thread_fetched("a", "thread-1", offline, Ok(&rows));
        assert_eq!(texts(&app), ["edited offline", "added offline"]);
        assert_eq!(app.client.rev.load(Ordering::Relaxed), 30);
        let (connection, revisions) = receipts.begin_request();
        let sampled = revisions.other;
        assert_eq!(sampled, 32);

        app.on_msg(Msg::Connected { since, connection, send_receipts: receipts.clone() });
        app.client.rev.store(sampled, Ordering::Relaxed);
        app.on_msg(Msg::Event(json!({"type": "hello", "rev": sampled, "catchUp": 0})));
        assert_eq!(receipts.thread_read_connection(), Some(connection));
        let stale = json!({"entries": [thread_entry(3, 90, "delayed old read")]});
        app.thread_fetched("a", "thread-1", offline, Ok(&stale));
        assert_eq!(texts(&app), ["edited offline", "added offline"]);

        let current = json!({"entries": [thread_entry(3, 33, "current read")]});
        app.thread_fetched("a", "thread-1", connection, Ok(&current));
        assert_eq!(texts(&app), ["edited offline", "added offline", "current read"]);
        assert_eq!(app.client.rev.load(Ordering::Relaxed), 32);
        assert_eq!(receipts.begin_request().1.other, 33);
    }

    #[tokio::test]
    async fn restored_thread_loads_its_backup_and_ignores_an_older_read() {
        let (url, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let client = crate::tui::net::Client::new(&url, Some("test"));
        let mut app = App::new(client, tx, url);
        bot_with(&mut app, &[("1", "working"), ("2", "working")]);
        app.open_thread("a", &app.bots["a"].work[0].clone());
        let opened = [next_request(&mut requests).await, next_request(&mut requests).await];
        assert!(opened.iter().any(|request| request.contains("threadEntries")));
        assert!(opened.iter().any(|request| request.contains("refreshThreadPr")));
        let old = read_reply(&app, "thread-1");
        let rows = |rows| Ok(json!({"entries": rows}));
        app.on_msg(Msg::Reply(
            old.clone(),
            rows(vec![thread_entry(1, 29, "edited after backup"), thread_entry(3, 30, "added after backup")]),
        ));
        let mut closed = thread_entry(2, 27, "closed thread");
        closed["botId"] = "thread-2".into();
        app.on_msg(Msg::Reply(read_reply(&app, "thread-2"), rows(vec![closed])));
        assert_eq!(texts(&app), ["edited after backup", "added after backup"]);
        let old_epoch = app.mirror_epoch();
        app.on_msg(Msg::Rewind(SendReceipts::default()));
        assert!(texts(&app).is_empty() && app.thread_entries.of("thread-2").count() == 0);
        bot_with(&mut app, &[("1", "working")]);
        app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.54.0"}))));
        assert!(next_request(&mut requests).await.contains("/api/track"));
        app.on_msg(Msg::Reply(old.clone(), Err("old read failed".into())));
        assert!(matches!(sheet(&app).fetched, Fetched::Loading));
        app.on_msg(Msg::ReplayComplete);
        assert!(next_request(&mut requests).await.contains("\"threadId\":\"thread-1\""));
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), rows(vec![thread_entry(1, 8, "from backup")])));
        app.on_msg(Msg::Reply(old, rows(vec![thread_entry(1, 29, "old edit"), thread_entry(4, 31, "late read")])));
        app.on_msg(Msg::Reply(After::Queued(old_epoch), Err("old unqueue failed".into())));
        assert!(app.hint.is_none());
        assert_eq!(texts(&app), ["from backup"]);
        let live = thread_entry(1, 13, "live from restored host");
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "thread": "thread-1", "rev": 13, "entry": live})));
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), rows(vec![thread_entry(1, 8, "from backup")])));
        assert_eq!(texts(&app), ["live from restored host"]);
    }

    #[tokio::test]
    async fn a_pending_thread_send_can_be_retried_after_restore_and_keeps_edits() {
        let mut app = test_app();
        let receipts = SendReceipts::default();
        app.on_msg(Msg::Connected { since: 1, connection: 0, send_receipts: receipts.clone() });
        hello(&mut app);
        let box_event = json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": [
            {"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}
        ]}});
        app.on_msg(Msg::Event(box_event.clone()));
        app.open_thread("a", &app.bots["a"].work[0].clone());
        key(&mut app, 'i');
        app.on_paste("keep my draft");
        let file = PathBuf::from("before.png");
        let Overlay::Thread(s) = app.overlays.last_mut().unwrap() else { panic!("thread is open") };
        s.files.push(file.clone());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let old_reply = send_reply(&app);
        let old_delivery = delivery(&app);
        let nonce = sheet(&app).sending.as_ref().unwrap().nonce.clone();
        app.on_msg(Msg::Reply(old_reply.clone(), Ok(old_delivery.clone())));
        receipts.invalidate_mirror();
        assert_eq!(sheet(&app).draft.text, "keep my draft");
        app.on_msg(Msg::Rewind(SendReceipts::default()));
        hello(&mut app);
        app.on_msg(Msg::Event(box_event));
        app.on_msg(Msg::ReplayComplete);
        assert_eq!(sheet(&app).draft.text, "keep my draft");
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file));

        app.on_key(KeyEvent::from(KeyCode::Enter));
        let new_reply = send_reply(&app);
        assert_eq!(sheet(&app).sending.as_ref().unwrap().nonce, nonce);
        app.on_msg(Msg::Reply(old_reply.clone(), Ok(old_delivery)));
        app.on_msg(Msg::Reply(old_reply, Err("late refusal".into())));
        assert!(sheet(&app).sending.as_ref().unwrap().task.is_some());
        assert_eq!(sheet(&app).files, [] as [PathBuf; 0]);
        app.on_paste(" with edits");
        let new_file = PathBuf::from("after.png");
        let Overlay::Thread(s) = app.overlays.last_mut().unwrap() else { panic!("thread is open") };
        s.files.push(new_file.clone());
        let sent = delivery(&app);
        reply_and_stream(&mut app, new_reply, Ok(sent));
        assert!(sheet(&app).sending.is_none());
        assert_eq!(sheet(&app).draft.text, "keep my draft with edits");
        assert_eq!(sheet(&app).files, &[new_file]);
    }

    #[tokio::test]
    async fn a_recalled_thread_message_fills_its_page_box_even_once_the_page_closed() {
        for reconnect in [false, true] {
            for (text, file, close) in [("two", "u2", false), ("one", "u1", true)] {
                let (url, mut requests) = recording_host().await;
                let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
                let mut app = App::new(test_app().client, tx, url.clone());
                app.on_msg(writable_task());
                let task = app.bots["a"].work[0].clone();
                let row = json!({
                    "id": "q", "botId": "thread-1", "seq": 1, "rev": 1, "kind": "user", "turn": 1,
                    "data": {"text": text, "status": "queued"}
                });
                stream_thread_entry(&mut app, &row);
                let receipts = SendReceipts::default();
                let (connection, _) = receipts.begin_request();
                app.on_msg(Msg::Connected { since: 1, connection, send_receipts: receipts.clone() });
                let hello =
                    json!({"type": "hello", "hostId": "original", "computerId": "local", "rev": 1, "catchUp": 0});
                app.on_msg(Msg::Event(hello.clone()));
                app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.63.0"}))));
                assert_eq!(app.confirmed_thread_connection(), Some(connection));
                app.open_thread("a", &task);
                app.client = crate::tui::net::Client::new(&url, Some("test"));

                if close {
                    key(&mut app, 'i');
                    app.on_key(KeyEvent::from(KeyCode::Up));
                } else {
                    key(&mut app, 'E');
                }
                let recall = thread_recall_reply(&mut replies, &mut requests, "q", false).await;
                app.client = test_app().client;
                if reconnect {
                    let (connection, _) = receipts.begin_request();
                    app.on_msg(Msg::Connected { since: 1, connection, send_receipts: receipts });
                    app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.63.0"}))));
                    assert_eq!(app.confirmed_thread_connection(), None);
                }
                if close {
                    app.on_key(KeyEvent::from(KeyCode::Esc));
                    key(&mut app, 'q');
                    assert!(app.overlays.is_empty(), "the page closed before the reply");
                }
                let upload = json!({"id": file, "name": "a.png"});
                let answer = json!({"text": text, "attachments": [upload]});
                app.on_msg(Msg::Reply(recall.clone(), Ok(answer.clone())));
                app.on_msg(Msg::Reply(recall, Ok(answer)));
                if reconnect {
                    assert!(app.thread_recalls.is_empty(), "an RPC hello does not confirm the events connection");
                    assert!(close || !sheet(&app).has_draft());
                    app.on_msg(Msg::Event(hello));
                }
                if close {
                    app.open_thread("a", &task);
                }
                assert_eq!(sheet(&app).draft.text, text, "the words are restored only once");
                assert_eq!(sheet(&app).recalled.as_deref(), Some(text), "↑ again asks for the one before");
                assert!(sheet(&app).typing);
                assert_eq!(sheet(&app).uploaded, [upload], "its file goes again by id, only once");
            }
        }
    }

    #[tokio::test]
    async fn a_parked_thread_recall_survives_only_on_its_original_computer_and_thread() {
        for (host, computer) in [("original", "local"), ("replacement", "other"), ("original", "other")] {
            let (url, mut requests) = recording_host().await;
            let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
            let mut app = App::new(test_app().client, tx, url.clone());
            app.on_msg(Msg::Event(
                json!({"type": "hello", "hostId": "original", "computerId": "local", "rev": 10, "catchUp": 0}),
            ));
            app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.59.1"}))));
            app.on_msg(writable_task());
            let task = app.bots["a"].work[0].clone();
            let row = json!({"id": "queued", "botId": "thread-1", "seq": 1, "rev": 10, "kind": "user", "turn": 1,
                "data": {"text": "recalled text", "status": "queued"}});
            stream_thread_entry(&mut app, &row);
            app.open_thread("a", &task);
            app.client = crate::tui::net::Client::new(&url, Some("test"));
            key(&mut app, 'E');
            let recall = thread_recall_reply(&mut replies, &mut requests, "queued", false).await;
            app.client = test_app().client;
            key(&mut app, 'q');
            assert!(app.overlays.is_empty());
            let upload = json!({"id": "upload", "name": "saved.png"});
            app.on_msg(Msg::Reply(recall, Ok(json!({"text": "recalled text", "attachments": [upload]}))));
            assert_eq!(app.thread_recalls.len(), 1);

            let epoch = app.mirror_epoch();
            app.on_msg(Msg::Rewind(SendReceipts::default()));
            assert_eq!(app.mirror_epoch(), epoch + 1);
            app.open_thread("a", &task);
            assert!(!sheet(&app).has_draft(), "the next hello hasn't proved which computer owns the thread");
            app.on_msg(Msg::Event(
                json!({"type": "hello", "hostId": host, "computerId": computer, "rev": 5, "catchUp": 1}),
            ));
            assert!(!sheet(&app).has_draft(), "the restored task has not been read");
            move_task(&mut app);
            app.on_msg(Msg::ReplayComplete);
            assert!(!sheet(&app).has_draft(), "another thread for the same task cannot consume the draft");
            assert_eq!(app.thread_recalls.len(), usize::from(computer == "local"));

            app.on_msg(writable_task());
            app.open_thread("a", &app.bots["a"].work[0].clone());
            if computer == "local" {
                assert_eq!(sheet(&app).draft.text, "recalled text");
                assert_eq!(sheet(&app).uploaded, [upload]);
                assert_eq!(sheet(&app).recalled.as_deref(), Some("recalled text"));
            } else {
                assert!(!sheet(&app).has_draft(), "even identical IDs on a replacement computer don't match");
            }
            assert!(app.thread_recalls.is_empty());
        }
    }

    #[tokio::test]
    async fn moved_edit_from_a_closed_thread_is_read_only_and_saves_using_its_original_upload_root() {
        let (url, mut requests) = recording_host().await;
        let (tx, mut messages) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(test_app().client, tx, url.clone());
        let hello = json!({"type": "hello", "hostId": "host", "computerId": "computer", "rev": 10, "catchUp": 0});
        app.on_msg(Msg::Event(hello.clone()));
        app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.63.0"}))));
        app.on_msg(writable_task());
        stream_thread_entry(
            &mut app,
            &json!({
                "id": "q", "botId": "thread-1", "seq": 1, "rev": 8, "kind": "user", "data": {"status": "queued"}
            }),
        );
        let original = app.bots["a"].work[0].clone();
        app.open_thread("a", &original);
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        key(&mut app, 'E');
        let recall = thread_recall_reply(&mut messages, &mut requests, "q", false).await;
        app.client = test_app().client;
        key(&mut app, 'q');
        assert!(app.overlays.is_empty());

        let receipts = SendReceipts::default();
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 10, connection, send_receipts: receipts });
        let available = Uuid::new_v4();
        let expired = Uuid::new_v4();
        let answer = json!({"text": "edit from original", "attachments": [
            {"id": available.to_string(), "name": "kept.txt", "size": 4},
            {"id": expired.to_string(), "name": "expired.txt", "size": 4},
            {"name": "unknown.txt"},
        ]});
        app.on_msg(Msg::Reply(recall.clone(), Ok(answer.clone())));
        assert!(app.thread_recalls.is_empty(), "no accepted stream yet");
        let Msg::Event(mut moved) = writable_task() else { unreachable!() };
        moved["bot"]["work"][0]["thread"] = "thread-2".into();
        moved["bot"]["work"][0]["talk"] = false.into();
        let mut catchup = hello;
        catchup["catchUp"] = 1.into();
        app.on_msg(Msg::Event(catchup));
        assert!(app.thread_recalls.is_empty(), "the stream has not shown the task's new thread yet");
        app.on_msg(Msg::Event(moved));
        app.on_msg(Msg::Reply(recall, Ok(answer)));
        app.open_thread("a", &app.bots["a"].work[0].clone());
        assert!(draw_terminal(&mut app).contains("Draft kept · V reviews"));
        assert!(!sheet(&app).has_draft());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (saw, mut reads) = tokio::sync::mpsc::unbounded_channel();
        let (track, mut tracked) = tokio::sync::mpsc::unbounded_channel();
        let router = Router::new()
            .route(
                "/api/readUpload",
                post(move |Json(body): Json<Value>| {
                    saw.send(body.clone()).unwrap();
                    async move {
                        if body["uploadId"] == available.to_string() {
                            (StatusCode::OK, Json(json!({"data": "ZGF0YQ==", "size": 4})))
                        } else {
                            (StatusCode::NOT_FOUND, Json(json!({"error": "unknown upload"})))
                        }
                    }
                }),
            )
            .route(
                "/api/track",
                post(move |Json(body): Json<Value>| {
                    let _ = track.send(body);
                    async { Json(json!({})) }
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("codync-kept-test-{}", Uuid::new_v4()));
        let downloads = dir.join("downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let local = dir.join("local.txt");
        std::fs::write(&local, b"local").unwrap();
        let original_key = ThreadDraftKey::new("a", "1", "thread-1");
        app.thread_recalls.get_mut(&original_key).unwrap().files.extend([local, dir.join("missing.txt")]);
        app.selected = Some("a".into());
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        app.client.artifact_export_dir = Some(downloads.clone());
        key(&mut app, 'V');
        let opened = tokio::time::timeout(Duration::from_secs(5), tracked.recv()).await.unwrap();
        assert_eq!(opened, Some(json!({"app": "tui", "event": "moved_thread_edit_opened"})));
        app.on_paste("not into the composer");
        let drawn = draw_terminal(&mut app);
        for text in ["read only", "edit from original", "kept.txt", "expired.txt", "unavailable", "f saves files"] {
            assert!(drawn.contains(text), "{text} not found in {drawn}");
        }
        key(&mut app, 'f');
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(message) = messages.recv().await {
                let done = matches!(&message, Msg::FileDownload { done: true, .. });
                app.on_msg(message);
                if done {
                    break;
                }
            }
        })
        .await
        .expect("download finished");
        for id in [available, expired] {
            assert_eq!(
                reads.try_recv().unwrap(),
                json!({"botId": "thread-1", "uploadId": id.to_string(), "offset": 0})
            );
        }
        assert!(reads.try_recv().is_err());
        assert_eq!(std::fs::read(downloads.join("kept.txt")).unwrap(), b"data");
        assert_eq!(std::fs::read(downloads.join("local.txt")).unwrap(), b"local");
        assert!(!downloads.join("expired.txt").exists() && !downloads.join("missing.txt").exists());
        assert!(draw_terminal(&mut app).contains("2 unavailable"));
        server.abort();
        std::fs::remove_dir_all(dir).unwrap();

        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(!sheet(&app).has_draft());
        assert!(app.drafts.is_empty(), "pasting in a read-only review doesn't mutate the root composer");

        let other_key = ThreadDraftKey::new("b", "1", "thread-1");
        app.thread_recalls.insert(other_key.clone(), ThreadDraft::default());
        let Overlay::Thread(replacement) = app.overlays.last_mut().unwrap() else { unreachable!() };
        replacement.draft = Editor::with("replacement draft");
        key(&mut app, 'V');
        key(&mut app, 'd');
        assert!(app.thread_recalls.contains_key(&original_key), "d asks before discarding");
        key(&mut app, 'd');
        assert!(!app.thread_recalls.contains_key(&original_key));
        assert!(app.thread_recalls.contains_key(&other_key));
        assert_eq!(sheet(&app).draft.text, "replacement draft");
    }

    #[tokio::test]
    async fn moved_edit_actions_expire_when_the_task_moves_again_or_the_stream_reconnects() {
        let (mut app, _, _, row) = restored_edit_draft("original", "local", true, false).await;
        let Msg::Event(mut moved) = writable_task() else { unreachable!() };
        moved["bot"]["work"][0]["thread"] = "thread-2".into();
        let mut moved_again = moved.clone();
        moved_again["bot"]["work"][0]["thread"] = "thread-3".into();

        for change in ["task", "connection"] {
            key(&mut app, 'V');
            key(&mut app, 'd');
            assert!(matches!(
                app.overlays.last(),
                Some(Overlay::Confirm(Confirm { act: ConfirmAct::DiscardMovedThreadDraft, .. }))
            ));
            if change == "task" {
                app.on_msg(Msg::Event(moved_again.clone()));
                app.on_msg(Msg::Event(moved.clone()));
            } else {
                let receipts = app.send_receipts.clone();
                let (connection, _) = receipts.begin_request();
                app.on_msg(Msg::Connected { since: 5, connection, send_receipts: receipts });
                app.on_msg(Msg::Event(json!({"type": "hello", "hostId": "original", "computerId": "local",
                    "rev": 5, "catchUp": 0})));
            }
            key(&mut app, 'd');
            assert_eq!(app.thread_recalls.len(), 1, "an expired confirmation doesn't discard");
            assert!(draw_terminal(&mut app).contains("Go back and reopen"));
            key(&mut app, 'f');
            assert!(app.download.is_none(), "an expired review doesn't save");
            app.on_key(KeyEvent::from(KeyCode::Esc));
        }
        app.on_msg(writable_task());
        app.open_thread("a", &app.bots["a"].work[0].clone());
        assert_eq!(sheet(&app).draft.text, "original text with edits");
        assert_eq!(sheet(&app).uploaded, row["data"]["attachments"].as_array().unwrap().as_slice());
        assert!(app.thread_recalls.is_empty(), "the original still resumes its own draft");
    }

    async fn restored_edit_draft(
        host: &str,
        computer: &str,
        moved: bool,
        bring_back: bool,
    ) -> (App, UnboundedReceiver<Msg>, UnboundedReceiver<String>, Value) {
        let (url, mut requests) = recording_host().await;
        let (tx, mut replies) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(test_app().client, tx, url.clone());
        app.on_msg(Msg::Event(json!({"type": "hello", "hostId": "original", "computerId": "local",
            "rev": 10, "catchUp": 0})));
        app.on_msg(Msg::Reply(After::Hello, Ok(json!({"version": "2.63.0"}))));
        app.on_msg(writable_task());
        app.overlays.push(Overlay::Thread(ThreadSheet::new("a".into(), "1".into(), "thread-1".into())));
        let upload = json!({"id": "uploaded", "name": "saved.txt"});
        let row = json!({"id": "original-entry", "botId": "thread-1", "seq": 12, "rev": 9, "kind": "user", "turn": 1,
            "data": {"text": "original text", "status": "queued", "clientNonce": "original-nonce",
                     "attachments": [upload]}});
        stream_thread_entry(&mut app, &row);
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        key(&mut app, 'E');
        let recall = thread_recall_reply(&mut replies, &mut requests, "original-entry", false).await;
        stream_thread_entry(&mut app, &recalled_tombstone(&row, 11));
        app.on_msg(Msg::Reply(recall, Ok(json!({"text": "original text", "attachments": [upload]}))));
        app.on_paste(" with edits");

        app.client = test_app().client;
        app.on_msg(Msg::Rewind(SendReceipts::for_connection(1)));
        app.on_msg(Msg::Connected { since: 0, connection: 1, send_receipts: app.send_receipts.clone() });
        app.on_msg(Msg::Event(json!({"type": "hello", "hostId": host, "computerId": computer,
            "rev": 9, "catchUp": 2})));
        if moved {
            move_task(&mut app);
        } else {
            app.on_msg(writable_task());
        }
        if bring_back {
            stream_thread_entry(&mut app, &row);
            app.on_key(KeyEvent::from(KeyCode::Enter));
        } else {
            app.on_msg(Msg::Event(json!({"type": "workflow"})));
        }
        assert!(sheet(&app).sending.is_none(), "ordinary Enter cannot send during restored catch-up");
        app.on_msg(Msg::ReplayComplete);
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        (app, replies, requests, row)
    }

    async fn draft_check_reply(replies: &mut UnboundedReceiver<Msg>) -> After {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Msg::Reply(after @ After::Sheet(Reply::ThreadDraftChecked { .. }), _) =
                    replies.recv().await.expect("a draft check reply")
                {
                    break after;
                }
            }
        })
        .await
        .expect("the draft check returned")
    }

    #[tokio::test]
    async fn restored_edit_enter_checks_the_original_entry_before_sending() {
        for outcome in ["queued", "sent", "missing", "uncertain", "steered", "unsupported"] {
            let (mut app, mut replies, mut requests, mut row) =
                restored_edit_draft("original", "local", false, outcome != "missing").await;
            app.on_key(KeyEvent::from(KeyCode::Enter));
            assert!(sheet(&app).sending.is_none(), "{outcome}: Enter starts a read, not a send");
            let request = next_request(&mut requests).await;
            assert!(request.starts_with("POST /api/history "));
            assert!(request.to_ascii_lowercase().contains("authorization: bearer test"));
            let (_, body) = request.split_once("\r\n\r\n").unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(body).unwrap(),
                json!({"botId": "thread-1", "beforeSeq": 13, "limit": 1})
            );
            let check = draft_check_reply(&mut replies).await;
            let stale_check = check.clone();
            if outcome == "sent" {
                row["data"]["status"] = "sent".into();
                row["rev"] = 10.into();
            } else if outcome == "missing" {
                row["id"] = "unrelated-with-the-same-text".into();
                row["data"]["status"] = "sent".into();
                row["data"]["clientNonce"] = "unrelated".into();
            }
            app.on_msg(Msg::Reply(
                check,
                if outcome == "uncertain" { Err("history unavailable".into()) } else { Ok(json!({"entries": [row]})) },
            ));
            if matches!(outcome, "queued" | "steered" | "unsupported") {
                let request = next_request(&mut requests).await;
                assert!(request.starts_with("POST /api/recallQueuedForEdit "));
                let (_, body) = request.split_once("\r\n\r\n").unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(body).unwrap(),
                    json!({"botId": "a", "taskId": "1", "expectedThreadId": "thread-1", "entryId": "original-entry",
                           "via": "key", "draftMerged": true})
                );
                let answer = match outcome {
                    "queued" => {
                        Ok(json!({"text": "original text", "attachments": [{"id": "uploaded", "name": "saved.txt"}]}))
                    }
                    "steered" => Ok(json!({"refused": "sending"})),
                    _ => Err(crate::tui::net::UPDATE_FOR_THREAD_WRITE.into()),
                };
                app.on_msg(Msg::Reply(draft_check_reply(&mut replies).await, answer));
                if outcome == "unsupported" {
                    assert_eq!(app.hint.as_ref().unwrap().0, crate::tui::net::UPDATE_FOR_THREAD_WRITE);
                }
            }
            assert_eq!(sheet(&app).draft.text, "original text with edits");
            assert_eq!(sheet(&app).uploaded, [json!({"id": "uploaded", "name": "saved.txt"})]);
            assert!(sheet(&app).sending.is_none(), "{outcome}: settling the original never submits");
            app.on_msg(Msg::Reply(stale_check, Ok(json!({"entries": []}))));
            app.on_key(KeyEvent::from(KeyCode::Enter));
            if matches!(outcome, "queued" | "missing") {
                let request = next_request(&mut requests).await;
                assert!(request.starts_with("POST /api/sendToExpectedThread "));
                let (_, body) = request.split_once("\r\n\r\n").unwrap();
                let body: Value = serde_json::from_str(body).unwrap();
                assert_eq!(body["text"], "original text with edits");
                assert_eq!(body["attachments"], json!(["uploaded"]));
                assert_eq!(body["expectedThreadId"], "thread-1");
                assert_ne!(body["clientNonce"], "original-nonce");
            } else {
                assert!(sheet(&app).sending.is_none(), "{outcome}: never post a second send");
            }
        }
    }

    #[tokio::test]
    async fn restored_edit_enter_never_checks_on_a_replacement_or_sends_into_a_moved_thread() {
        for (host, computer, moved) in
            [("replacement", "local", false), ("original", "other", false), ("original", "local", true)]
        {
            let (mut app, _, mut requests, _) = restored_edit_draft(host, computer, moved, true).await;
            app.on_key(KeyEvent::from(KeyCode::Enter));
            assert!(sheet(&app).sending.is_none());
            assert!(requests.try_recv().is_err());
            if moved {
                assert_eq!(sheet(&app).thread, "thread-2");
                assert!(!sheet(&app).has_draft());
                app.on_paste("a new message");
                app.on_key(KeyEvent::from(KeyCode::Enter));
                let request = next_request(&mut requests).await;
                assert!(request.starts_with("POST /api/send "));
                assert!(request.contains(r#""expectedThreadId":"thread-2""#));
                assert!(!request.contains("original text") && !request.contains("uploaded"));
                app.client = test_app().client;
                deliver_thread_send(&mut app);
                app.on_msg(writable_task());
                app.open_thread("a", &app.bots["a"].work[0].clone());
                assert_eq!(sheet(&app).draft.text, "original text with edits");
                assert_eq!(sheet(&app).uploaded[0]["id"], "uploaded");
            } else {
                assert_eq!(sheet(&app).draft.text, "original text with edits");
                assert_eq!(sheet(&app).uploaded[0]["id"], "uploaded");
            }
        }
    }

    #[tokio::test]
    async fn a_file_dropped_while_writing_to_a_thread_goes_with_the_next_message() {
        let mut app = test_app();
        hello(&mut app);
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true,
            "talkFiles": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        key(&mut app, 'i');
        let file = std::env::temp_dir().join(format!("codync-thread-{}.png", Uuid::new_v4()));
        std::fs::write(&file, b"png").expect("written");
        let path = file.display().to_string();
        app.on_paste(&path);
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file), "attached, not typed");
        assert_eq!(sheet(&app).draft.text, "");
        app.on_key(KeyEvent::from(KeyCode::Backspace));
        assert!(sheet(&app).files.is_empty(), "⌫ on an empty draft drops it");
        app.on_paste(&path);
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let sending = |app: &App| sheet(app).sending.as_ref().map(|sent| (sent.text.clone(), sent.files.len()));
        assert_eq!(sending(&app), Some((String::new(), 1)), "a file alone is a message, out of the box");
        app.on_msg(Msg::Reply(send_reply(&app), Err("refused".into())));
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file), "refused: it comes back to the box");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        app.on_paste(&path);
        deliver_thread_send(&mut app);
        assert_eq!(sheet(&app).files.len(), 1, "delivered: only the file added meanwhile stays");

        // A host that doesn't say its threads take files: the path is typed.
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.on_paste(&path);
        assert_eq!(sheet(&app).draft.text, path);
        let _ = std::fs::remove_file(file);
    }

    #[tokio::test]
    async fn the_thread_takes_what_the_user_types_and_the_chats_keys_for_what_waits() {
        let mut app = test_app();
        hello(&mut app);
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true},
            {"id": "r", "title": "Digest", "status": "working", "thread": "thread-2", "source": {"kind": "routine"}}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.host_version = "2.49.1".into();
        let hint = |app: &mut App| app.hint.take().map(|(text, _)| text).unwrap_or_default();
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);

        // `i` gives the keys to the composer; ↵ sends, and the draft stays until the host has the message.
        key(&mut app, 'i');
        for c in "also q".chars() {
            key(&mut app, c);
        }
        assert!(sheet(&app).typing && sheet(&app).draft.text == "also q", "q types, it doesn't close");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).sending.as_ref().map(|sent| sent.text.as_str()), Some("also q"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(hint(&mut app), "Sending…", "one at a time");
        app.on_msg(Msg::Reply(send_reply(&app), Err("\"Fix login\" hasn't started yet".into())));
        assert_eq!(hint(&mut app), "\"Fix login\" hasn't started yet");
        assert_eq!(sheet(&app).draft.text, "also q", "refused: the words stay");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        deliver_thread_send(&mut app);
        assert!(sheet(&app).draft.text.is_empty() && sheet(&app).sending.is_none());

        // What waits in the thread: `S` sends the next one now, `D` takes back the last, as in a chat.
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(
            !sheet(&app).typing && matches!(app.overlays.last(), Some(Overlay::Thread(_))),
            "esc leaves the composer"
        );
        key(&mut app, 'S');
        assert_eq!(hint(&mut app), "No message waiting");
        let told = json!({"id": "t1", "botId": "thread-1", "seq": 1, "rev": 1, "kind": "user", "turn": 1,
            "data": {"text": "Fix login", "from": "host", "status": "queued"}});
        let waits = json!({"id": "t2", "botId": "thread-1", "seq": 2, "rev": 2, "kind": "user", "turn": 2,
            "data": {"text": "also q", "status": "queued"}});
        let app_says = json!({"id": "t3", "botId": "thread-1", "seq": 3, "rev": 3, "kind": "user", "turn": 3,
            "data": {"text": "renamed", "mcp": {"label": "Cursor"}, "status": "queued"}});
        for entry in [&told, &waits, &app_says] {
            app.on_msg(Msg::Event(
                json!({"type": "threadEntry", "rev": entry["rev"], "thread": "thread-1", "entry": entry}),
            ));
        }
        let queued: Vec<&str> = app.thread_entries.queued("thread-1").iter().map(|e| e.id.as_str()).collect();
        assert_eq!(queued, ["t2"], "what the host or an outside app told the thread is no message of the user's");
        key(&mut app, 'S');
        assert_eq!(hint(&mut app), "Sending now…");
        key(&mut app, 'D');
        assert_eq!(hint(&mut app), "Removed");
        let mut gone = waits.clone();
        gone["rev"] = 3.into();
        gone["data"]["removed"] = true.into();
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": 3, "thread": "thread-1", "entry": gone})));
        assert_eq!(app.thread_entries.of("thread-1").count(), 2, "a message taken back leaves the transcript");

        // A routine's run is read, not written to.
        app.overlays.clear();
        let run = app.bots["a"].work[1].clone();
        app.open_thread("a", &run);
        key(&mut app, 'i');
        assert!(!sheet(&app).typing);
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.overlays.is_empty(), "a read-only thread with no draft closes directly");
    }

    #[tokio::test]
    async fn a_paste_goes_to_the_thread_being_written() {
        let mut app = test_app();
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.selected = Some("a".into());
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        key(&mut app, 'i');
        app.on_paste("run the tests");
        assert_eq!(sheet(&app).draft.text, "run the tests");
        assert!(app.draft().text.is_empty(), "not the chat's");
    }

    #[tokio::test]
    async fn the_transcript_follows_the_thread_that_took_its_task_since() {
        let mut app = test_app();
        let work = |thread: &str| json!([{"id": "i", "title": "Fix login", "status": "working", "thread": thread}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work("thread-1")}})));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        app.on_msg(Msg::Reply(read_reply(&app, "thread-1"), Ok(json!({"entries": []}))));
        // Tried again elsewhere, or replaced: a new thread has the task now.
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work("thread-2")}})));
        assert_eq!(sheet(&app).thread, "thread-2");
        assert!(matches!(sheet(&app).fetched, Fetched::Loading), "its transcript loads");
        app.on_msg(Msg::Rewind(SendReceipts::default()));
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work("thread-1")}})));
        assert_eq!(sheet(&app).thread, "thread-1", "the first restored snapshot can reassign the task");
    }

    #[tokio::test]
    async fn enter_on_a_picked_line_shows_what_the_thread_put_in_the_chat_there() {
        let mut app = test_app();
        let work = json!([{"id": "i", "title": "Fix login", "status": "needsYou", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let thread = json!({"id": "thread-1", "title": "Fix login"});
        let chat = |id: &str, seq: i64, kind: &str, data: Value| {
            let entry = json!({"id": id, "botId": "a", "seq": seq, "kind": kind, "turn": 1, "data": data});
            json!({"type": "entry", "entry": entry})
        };
        let file = json!({"final": true, "thread": thread, "files": [{"id": "f1", "name": "log.txt", "size": 3}]});
        let card = json!({"status": "pending", "title": "Run tests", "thread": thread, "task": "i",
            "options": [{"optionId": "ok", "name": "Allow", "kind": "allow_once"}]});
        app.on_msg(Msg::Event(chat("file", 1, "agent", file)));
        app.on_msg(Msg::Event(chat("card", 2, "permission", card)));
        let own = app.bots["a"].work[0].clone();
        let opened = |app: &mut App| {
            app.overlays.clear();
            app.open_thread("a", &own);
        };

        // The card it waits on: the chat's end, where the chat's keys answer it.
        opened(&mut app);
        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("card"), "the newest first");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.overlays.is_empty() && app.focus == Focus::Chat && app.chat_page);
        assert_eq!((app.selected.as_deref(), app.pick.as_deref()), (Some("a"), None));

        // The file: picked in the chat, which brings it on screen.
        opened(&mut app);
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(app.pick.as_deref(), Some("file"));

        // Esc lets go of the pick first; ↵ then types, as before.
        opened(&mut app);
        app.on_key(KeyEvent::from(KeyCode::BackTab));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(sheet(&app).pick.is_none());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(sheet(&app).typing);

        app.on_paste("draft for the thread");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        for kind in [KeyEventKind::Repeat, KeyEventKind::Press, KeyEventKind::Press] {
            app.on_key(KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, kind));
            assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        }
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(sheet(&app).draft.text, "draft for the thread");
        assert_eq!(sheet(&app).pick.as_deref(), Some("card"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        key(&mut app, 'd');
        assert!(app.overlays.is_empty() && app.focus == Focus::Chat && app.pick.is_none());
    }

    fn shared_file(rev: i64, thread: &str) -> Msg {
        Msg::Event(json!({"type": "entry", "rev": rev, "entry": {
            "id": "file", "botId": "a", "seq": 1, "rev": rev, "kind": "agent", "turn": 1,
            "data": {"final": true, "thread": {"id": thread}, "files": [{"id": "f", "name": "log.txt", "size": 3}]}
        }}))
    }

    fn draw_terminal(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
        terminal.draw(|frame| crate::tui::view::draw(frame, app)).expect("draw the terminal");
        terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect()
    }

    fn go_to_preserves_a_thread_until_its_send_succeeds(choose_bot: impl Fn(&mut App), focus: Focus) {
        let file = PathBuf::from("draft.txt");
        let go_to = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL);
        let escape = KeyEvent::from(KeyCode::Esc);
        let search = |app: &mut App| {
            app.on_key(go_to);
            app.on_paste("Second");
            app.on_key(KeyEvent::from(KeyCode::Down));
        };
        let assert_picker_kept = |app: &App| {
            assert!(matches!(app.overlays.as_slice(), [Overlay::Thread(_), Overlay::Goto(g)]
                if g.query.text == "Second" && g.cursor == 1));
            assert_eq!(app.selected.as_deref(), Some("a"));
        };
        for delivered in [false, true] {
            let mut app = test_app();
            hello(&mut app);
            open_pending_file_send(&mut app, file.clone());
            for (id, name) in [("b", "Second beta"), ("c", "Second alpha")] {
                app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": id, "name": name}})));
            }
            app.select("a");
            let reply = send_reply(&app);
            let result = if delivered { Ok(delivery(&app)) } else { Err("refused".into()) };

            search(&mut app);
            choose_bot(&mut app);
            assert_picker_kept(&app);
            assert!(draw_terminal(&mut app).contains(tr("Sending…").as_ref()));

            app.on_key(escape);
            assert!(sheet(&app).send_in_flight(), "Esc closes Go to while the thread still waits");
            search(&mut app);
            reply_and_stream(&mut app, reply, result);
            choose_bot(&mut app);
            if delivered {
                assert!(app.overlays.is_empty());
                assert_eq!(app.selected.as_deref(), Some("b"));
                assert_eq!(app.focus, focus);
                assert_eq!(app.typing, focus == Focus::Chat);
                if app.typing {
                    key(&mut app, 'm');
                    assert_eq!(app.drafts["b"].text, "m");
                }
            } else {
                assert_picker_kept(&app);
                let drawn = draw_terminal(&mut app);
                assert!(drawn.contains(&format!("{} · esc back", tr("Draft kept"))));
                assert!(drawn.contains("refused"));
                app.on_key(escape);
                assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
                key(&mut app, 'q');
                assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
                key(&mut app, 'd');
                assert!(app.overlays.is_empty());
            }
        }
    }

    #[tokio::test]
    async fn go_to_enter_keeps_a_thread_draft_and_opens_a_safe_bot_in_the_composer() {
        go_to_preserves_a_thread_until_its_send_succeeds(|app| app.on_key(KeyEvent::from(KeyCode::Enter)), Focus::Chat);
    }

    fn go_to_from_loaded_thread(status: &str) -> App {
        let mut app = test_app();
        bot_with(&mut app, &[("1", status)]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B"}})));
        key(&mut app, 'R');
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).thread, "thread-1");
        app.on_msg(Msg::Reply(
            read_reply(&app, "thread-1"),
            Ok(json!({"entries": [thread_entry(1, 1, "the earlier transcript")]})),
        ));
        assert!(matches!(sheet(&app).fetched, Fetched::Loaded));
        assert_eq!(texts(&app), ["the earlier transcript"]);

        app.on_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        key(&mut app, 'b');
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(app.selected.as_deref(), Some("b"));
        assert!(matches!(app.overlays.as_slice(), [Overlay::Details(_)]));
        app
    }

    #[tokio::test]
    async fn go_to_enter_releases_the_closed_recent_threads_transcript() {
        let app = go_to_from_loaded_thread("done");
        assert!(texts(&app).is_empty(), "the closed, finished thread releases its transcript");
    }

    #[tokio::test]
    async fn go_to_enter_keeps_the_closed_working_threads_transcript() {
        let app = go_to_from_loaded_thread("working");
        assert_eq!(texts(&app), ["the earlier transcript"]);
    }

    async fn go_to_keeps_an_open_bot_settings_form(select_bot: impl FnOnce(&mut App)) -> App {
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "hello", "rev": 0, "catchUp": 0})));
        bot_with(&mut app, &[]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B"}})));
        let instructions = "Keep the working draft";
        key(&mut app, 'e');
        app.on_key(KeyEvent::from(KeyCode::Tab));
        for c in instructions.chars() {
            key(&mut app, c);
        }
        assert!(draw_terminal(&mut app).contains(instructions));

        app.on_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        key(&mut app, 'b');
        select_bot(&mut app);
        assert_eq!(app.selected.as_deref(), Some("b"));
        let [Overlay::Form(form)] = app.overlays.as_slice() else { panic!("A's settings form stays open") };
        assert_eq!(form.bot_id, "a");
        assert_eq!(form.current(), Field::Instructions);
        assert_eq!(form.instructions.text, instructions);
        assert!(draw_terminal(&mut app).contains(instructions));

        let (url, mut requests) = recording_host().await;
        app.client = crate::tui::net::Client::new(&url, Some("test"));
        app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        let request = next_request(&mut requests).await;
        let (headers, body) = request.split_once("\r\n\r\n").expect("an HTTP request");
        assert!(headers.starts_with("POST /api/updateBot "));
        assert_eq!(
            serde_json::from_str::<Value>(body).expect("a JSON body"),
            json!({"id": "a", "description": instructions})
        );
        let Some(Overlay::Form(form)) = app.overlays.last() else { panic!("the settings form is saving") };
        let request = form.saving.expect("settings save request");
        app.on_msg(Msg::Reply(
            After::Saved(app.bot_save(request)),
            Ok(json!({
                "bot": {"id": "a", "name": "A", "description": instructions}
            })),
        ));
        assert!(app.overlays.is_empty());
        assert_eq!(app.bots["a"].description, instructions);
        app
    }

    #[tokio::test]
    async fn go_to_enter_keeps_an_open_bot_settings_form() {
        let mut app = go_to_keeps_an_open_bot_settings_form(|app| app.on_key(KeyEvent::from(KeyCode::Enter))).await;
        key(&mut app, 'm');
        assert_eq!(app.drafts["b"].text, "m");
    }

    #[tokio::test]
    async fn go_to_click_keeps_an_open_bot_settings_form() {
        let app = go_to_keeps_an_open_bot_settings_form(click_go_to_bot_b).await;
        assert_eq!(app.focus, Focus::Roster);
    }

    #[tokio::test]
    async fn go_to_enter_closes_a_thread_with_its_prompt_and_keeps_other_edits() {
        let mut app = test_app();
        bot_with(&mut app, &[("1", "working")]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B"}})));
        app.custom_icons = true;
        key(&mut app, 'e');
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_paste("Keep instructions");
        app.on_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_paste("draft-icon.png");

        let go_to = |app: &mut App, query: &str| {
            app.on_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
            app.on_paste(query);
            app.on_key(KeyEvent::from(KeyCode::Enter));
        };
        go_to(&mut app, "Details of this bot");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).task, "1");
        key(&mut app, 'X');
        assert!(draw_terminal(&mut app).contains(tr("Stop this task?").as_ref()));

        go_to(&mut app, "B");
        assert_eq!(app.selected.as_deref(), Some("b"));
        let [Overlay::Form(form), Overlay::Fields(fields), Overlay::Details(_)] = app.overlays.as_slice() else {
            panic!("the form, icon editor and Details stay open")
        };
        assert_eq!(form.instructions.text, "Keep instructions");
        assert_eq!(fields.inputs[0].ed.text, "draft-icon.png");

        key(&mut app, 'X');
        go_to(&mut app, "B");
        assert!(draw_terminal(&mut app).contains(tr("Stop this task?").as_ref()), "Details keeps its confirmation");
        key(&mut app, 'q');
        key(&mut app, 'q');
        assert!(draw_terminal(&mut app).contains("draft-icon.png"));
    }

    fn click_go_to_bot_b(app: &mut App) {
        draw_terminal(app);
        let row = app.hits.clicks.iter().find(|(_, hit)| matches!(hit, Click::Bot(id) if id == "b"));
        let (rect, _) = row.expect("the bot row is on screen");
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        });
    }

    #[tokio::test]
    async fn go_to_click_keeps_a_thread_draft_and_opens_a_safe_bot_in_the_roster() {
        go_to_preserves_a_thread_until_its_send_succeeds(click_go_to_bot_b, Focus::Roster);
    }

    #[tokio::test]
    async fn go_to_can_open_an_action_over_a_thread_draft() {
        let mut app = test_app();
        let file = PathBuf::from("draft.txt");
        open_draft(&mut app, "draft text", file.clone());
        app.on_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        app.on_paste("Keys");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.as_slice(), [Overlay::Thread(_), Overlay::Help(_)]));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(sheet(&app).draft.text, "draft text");
        assert_eq!(sheet(&app).files, &[file]);
    }

    #[tokio::test]
    async fn a_chat_reference_keeps_a_draft_in_the_thread_underneath() {
        let file = PathBuf::from("draft.txt");
        for delivered in [false, true] {
            let mut app = test_app();
            hello(&mut app);
            open_pending_file_send(&mut app, file.clone());
            let reply = send_reply(&app);
            let result = if delivered { Ok(delivery(&app)) } else { Err("refused".into()) };
            app.overlays.push(Overlay::Thread(ThreadSheet::new("a".into(), "2".into(), "thread-2".into())));
            app.on_msg(shared_file(1, "thread-2"));
            app.on_key(KeyEvent::from(KeyCode::Tab));
            app.on_key(KeyEvent::from(KeyCode::Enter));
            assert_eq!(sheet(&app).pick.as_deref(), Some("file"));
            let waiting = draw_terminal(&mut app);

            reply_and_stream(&mut app, reply, result);
            if delivered {
                assert!(draw_terminal(&mut app).contains("↵ shows it in the chat"));
                app.on_key(KeyEvent::from(KeyCode::Enter));
                assert!(app.overlays.is_empty() && app.chat_page);
                assert_eq!(app.pick.as_deref(), Some("file"));
            } else {
                for _ in 0..2 {
                    app.on_key(KeyEvent::from(KeyCode::Enter));
                }
                assert_eq!(app.overlays.len(), 2, "the chat jump keeps the underlying thread open");
                assert_eq!(sheet(&app).pick.as_deref(), Some("file"));
                let drawn = draw_terminal(&mut app);
                assert!(drawn.contains(&format!("{} · q back · esc clears pick", tr("Draft kept"))));
                assert_eq!(drawn.matches(tr("Draft kept").as_ref()).count(), 1);
                assert!(drawn.contains("refused"));
                assert!(!drawn.contains("↵ shows it in the chat"));
                app.on_key(KeyEvent::from(KeyCode::Esc));
                assert_eq!(app.overlays.len(), 2);
                assert!(sheet(&app).pick.is_none());
                app.on_key(KeyEvent::from(KeyCode::Esc));
                assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
            }
            assert!(waiting.contains(&format!("{} · q back", tr("Sending…"))));
            assert!(!waiting.contains("↵ shows it in the chat"));
        }
    }

    #[tokio::test]
    async fn a_pending_file_send_keeps_the_thread_open_until_the_receipt() {
        let mut app = test_app();
        let file = PathBuf::from("draft.txt");
        hello(&mut app);
        open_draft(&mut app, "", file.clone());
        app.on_msg(shared_file(1, "thread-1"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let reply = send_reply(&app);
        let sent = delivery(&app);
        app.on_key(KeyEvent::from(KeyCode::Esc));
        for code in [KeyCode::Esc, KeyCode::Char('q')] {
            app.on_key(KeyEvent::from(code));
            assert!(sheet(&app).send_in_flight());
        }
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(sheet(&app).send_in_flight());
        assert_eq!(sheet(&app).pick.as_deref(), Some("file"));

        app.on_msg(Msg::Reply(reply, Err("refused".into())));
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        key(&mut app, 'i');
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(delivery(&app), sent, "retry sends with the original nonce");
        let reply = send_reply(&app);
        reply_and_stream(&mut app, reply, Ok(sent));
        assert!(sheet(&app).sending.is_none() && sheet(&app).files.is_empty());
        app.on_key(KeyEvent::from(KeyCode::Esc));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.overlays.is_empty() && app.chat_page);
        assert_eq!(app.pick.as_deref(), Some("file"));
    }

    #[tokio::test]
    async fn a_pending_send_leaves_other_threads_alone_and_replayed_files_can_be_discarded() {
        let mut app = test_app();
        let file = PathBuf::from("draft.txt");
        hello(&mut app);
        open_draft(&mut app, "", file.clone());
        app.on_key(KeyEvent::from(KeyCode::Enter));
        app.on_paste("new draft");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        key(&mut app, 'q');
        assert!(sheet(&app).send_in_flight());

        let original = sheet(&app).task(&app).expect("writable task");
        let other = WorkTask { id: "2".into(), thread: Some("thread-2".into()), ..original.clone() };
        app.open_thread("a", &other);
        app.on_msg(shared_file(1, "thread-2"));
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).thread, "thread-2");
        assert_eq!(sheet(&app).pick.as_deref(), Some("file"));
        key(&mut app, 'q');
        assert_eq!(sheet(&app).thread, "thread-1");
        assert!(sheet(&app).send_in_flight());

        app.on_msg(Msg::Rewind(SendReceipts::default()));
        assert_eq!(sheet(&app).files, &[file]);
        assert_eq!(sheet(&app).draft.text, "new draft");
        key(&mut app, 'q');
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        key(&mut app, 'd');
        assert!(app.overlays.is_empty());
    }

    #[tokio::test]
    async fn a_reference_that_changed_threads_cannot_discard_the_draft() {
        let mut app = test_app();
        let file = PathBuf::from("draft.txt");
        open_draft(&mut app, "keep", file.clone());
        app.on_msg(shared_file(1, "thread-1"));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));

        app.on_msg(shared_file(2, "thread-2"));
        assert!(app.shared("a", "thread-1").is_empty());
        key(&mut app, 'd');
        assert_eq!(sheet(&app).draft.text, "keep");
        assert_eq!(sheet(&app).files, &[file]);
        assert!(sheet(&app).pick.is_none());
    }

    #[tokio::test]
    async fn a_rewind_holds_reference_input_until_escape_but_keeps_plain_close_confirmation() {
        let mut app = test_app();
        let file = PathBuf::from("draft.txt");
        open_draft(&mut app, "keep", file.clone());
        app.on_msg(shared_file(1, "thread-1"));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        app.on_msg(Msg::Rewind(SendReceipts::default()));
        let check_notice = |app: &mut App| {
            for kind in [KeyEventKind::Press, KeyEventKind::Repeat, KeyEventKind::Press] {
                app.on_key(KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::NONE, kind));
            }
            key(app, 'd');
            let [Overlay::Thread(thread), Overlay::ThreadDraftKept] = app.overlays.as_slice() else {
                panic!("the notice still covers the thread");
            };
            assert!(!thread.typing && thread.sending.is_none() && thread.pick.is_none());
            assert_eq!(thread.draft.text, "keep");
            assert_eq!(thread.files, std::slice::from_ref(&file));
        };
        check_notice(&mut app);
        hello(&mut app);
        app.on_msg(writable_task());
        check_notice(&mut app);
        app.on_msg(Msg::ReplayComplete);
        check_notice(&mut app);
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(!sheet(&app).typing && sheet(&app).task(&app).is_some_and(|task| task.talk));

        key(&mut app, 'q');
        app.on_msg(Msg::Rewind(SendReceipts::default()));
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        key(&mut app, 'd');
        assert!(app.overlays.is_empty());
    }

    #[tokio::test]
    async fn what_a_thread_asked_another_bot_opens_their_conversation_after_discarding_a_draft() {
        let mut app = test_app();
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "A ⇄ Reviewer", "kind": "group",
            "members": ["a"], "conversation": {"peer": {"id": "r", "name": "Reviewer"}}}})));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        let asked = json!({"id": "ask", "botId": "thread-1", "seq": 1, "rev": 1, "kind": "notice", "turn": 1,
            "data": {"text": "Messaged Reviewer", "conversation": {"id": "c", "name": "Reviewer", "status": "sent"}}});
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "thread": "thread-1", "entry": asked})));
        let alone = json!({"id": "alone", "botId": "thread-1", "seq": 2, "rev": 2, "kind": "notice", "turn": 1,
            "data": {"conclusion": {"conversation": "", "from": "A", "text": "Done", "level": "allow"}}});
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "thread": "thread-1", "entry": alone})));
        key(&mut app, 'i');
        key(&mut app, 'x');
        app.on_key(KeyEvent::from(KeyCode::Esc));
        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("ask"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(Overlay::Confirm(_))));
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(sheet(&app).draft.text, "x");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        key(&mut app, 'd');
        assert!(app.overlays.is_empty());
        assert_eq!(app.selected.as_deref(), Some("c"));
    }

    #[tokio::test]
    async fn the_threads_cards_answer_in_the_thread_as_in_the_chat() {
        let mut app = test_app();
        hello(&mut app);
        let work = json!([{"id": "i", "title": "Fix login", "status": "needsYou", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let thread = json!({"id": "thread-1", "title": "Fix login"});
        let chat = |id: &str, seq: i64, kind: &str, mut data: Value| {
            data["thread"] = thread.clone();
            data["task"] = json!("i");
            let entry = json!({"id": id, "botId": "a", "seq": seq, "kind": kind, "turn": 1, "data": data});
            Msg::Event(json!({"type": "entry", "entry": entry}))
        };
        let options = json!([{"optionId": "ok", "name": "Allow", "kind": "allow_once"},
            {"optionId": "no", "name": "Deny", "kind": "reject_once"}]);
        let approval = |title: &str| json!({"status": "pending", "title": title, "options": options});
        app.on_msg(chat("old", 1, "permission", approval("Read the logs")));
        app.on_msg(chat("card", 2, "permission", approval("Run tests")));
        let choice =
            json!({"decision": true, "status": "pending", "question": "Squash?", "choices": ["Squash", "Merge"]});
        app.on_msg(chat("choice", 3, "notice", choice));
        let meta = json!([{"id": "f1", "name": "log.txt", "size": 3, "sha256": "00"}]);
        let file = json!({"text": "log.txt", "final": true, "files": meta});
        app.on_msg(chat("file", 4, "agent", file));
        let artifact = json!({"text": "Report", "final": true, "artifact": {"id": "art-1", "title": "Report"}});
        app.on_msg(chat("art", 5, "agent", artifact));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        let pick = |app: &mut App, id: &str| match app.overlays.last_mut() {
            Some(Overlay::Thread(s)) => s.pick = Some(id.to_owned()),
            _ => panic!("no transcript is open"),
        };
        let hint = |app: &App| app.hint.as_ref().map(|(text, _)| text.clone()).unwrap_or_default();

        // Nothing picked: `o` is the page's, and opens nothing.
        app.on_key(KeyEvent::from(KeyCode::Char('o')));
        assert_eq!(hint(&app), "");
        // The picked card first: 1 answers the older approval.
        pick(&mut app, "old");
        app.on_key(KeyEvent::from(KeyCode::Char('1')));
        assert_eq!(app.answering.get("old").map(String::as_str), Some("ok"));
        assert!(!app.answering.contains_key("card"), "only the picked one");
        // Else the newest: N denies the newer approval and gives the keys to the thread's composer, to say why.
        app.on_key(KeyEvent::from(KeyCode::Esc));
        app.on_key(KeyEvent::from(KeyCode::Char('N')));
        assert_eq!(app.answering.get("card").map(String::as_str), Some("no"));
        assert!(sheet(&app).typing, "N writes to the thread");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        // A choice: F2 picks its second, as 2 does.
        app.on_key(KeyEvent::from(KeyCode::F(2)));
        assert_eq!(app.answering.remove("choice").as_deref(), Some("Merge"));
        app.on_key(KeyEvent::from(KeyCode::Char('2')));
        assert_eq!(app.answering.get("choice").map(String::as_str), Some("Merge"), "the newest card of any kind");
        // A picked file saves; a picked artifact opens in the browser.
        pick(&mut app, "file");
        app.on_key(KeyEvent::from(KeyCode::Char('f')));
        assert!(hint(&app).starts_with("Downloading"), "{}", hint(&app));
        pick(&mut app, "art");
        app.on_key(KeyEvent::from(KeyCode::Char('o')));
        assert!(hint(&app).starts_with("Opening the artifact"), "{}", hint(&app));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "it stays open");

        app.on_key(KeyEvent::from(KeyCode::Esc));
        app.answering.clear();
        app.on_msg(Msg::Disconnected { since: 0 });
        app.on_key(KeyEvent::from(KeyCode::Char('1')));
        assert!(app.answering.is_empty(), "a disconnected card cannot answer");
    }

    type ArtifactRead = (Value, oneshot::Sender<()>);

    async fn thread_with_shared_artifact() -> (App, UnboundedReceiver<ArtifactRead>, UnboundedReceiver<Msg>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let url = format!("http://{}", listener.local_addr().expect("the fixture address"));
        let (requests, reads) = tokio::sync::mpsc::unbounded_channel();
        let router = Router::new().route(
            "/api/readArtifact",
            post(move |Json(body): Json<Value>| {
                let (release, held) = oneshot::channel();
                let _ = requests.send((body, release));
                async move {
                    let _ = held.await;
                    (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error": "fixture artifact unavailable"})))
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, router).await.expect("the fixture serves") });
        let (tx, messages) = tokio::sync::mpsc::unbounded_channel();
        let client = crate::tui::net::Client::new(&url, Some("test"));
        let mut app = App::new(client, tx, url);
        hello(&mut app);
        app.on_msg(writable_task());
        app.on_msg(shared_file(1, "thread-1"));
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {
            "id": "art", "botId": "a", "seq": 2, "turn": 1, "kind": "agent",
            "data": {"final": true, "thread": {"id": "thread-1"}, "artifact": {"id": "art-1", "title": "Report"}}
        }})));
        app.open_thread("a", &app.bots["a"].work[0].clone());
        (app, reads, messages)
    }

    async fn artifact_read(reads: &mut UnboundedReceiver<ArtifactRead>) -> oneshot::Sender<()> {
        let (body, release) = tokio::time::timeout(Duration::from_secs(5), reads.recv())
            .await
            .expect("the host receives readArtifact")
            .expect("the fixture is listening");
        assert_eq!(body, json!({"botId": "a", "artifactId": "art-1", "offset": 0}));
        release
    }

    #[tokio::test]
    async fn f_cancels_the_threads_running_download_after_disconnect() {
        let (mut app, mut reads, _messages) = thread_with_shared_artifact().await;
        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("art"));
        key(&mut app, 'f');
        let _held = artifact_read(&mut reads).await;
        assert!(app.download.is_some(), "the host is holding the running download");

        app.send_receipts.invalidate_connection();
        app.on_msg(Msg::Disconnected { since: 1 });
        key(&mut app, 'f');
        assert!(app.download.is_none(), "f cancels the running download after disconnect");
        assert_eq!(app.hint.as_ref().map(|(text, _)| text.as_str()), Some("Download cancelled · f retries"));
    }

    #[tokio::test]
    async fn a_picked_thread_artifact_and_file_are_actionable_during_mirror_replay() {
        let (mut app, mut reads, mut messages) = thread_with_shared_artifact().await;
        app.on_msg(Msg::ReplayStarted);
        key(&mut app, 'o');
        assert!(app.download.is_none(), "o needs an explicit pick");
        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("art"));
        key(&mut app, 'o');
        assert!(app.download.is_some(), "o starts loading the picked artifact during replay");
        artifact_read(&mut reads).await.send(()).expect("the fixture has the read");
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let msg = messages.recv().await.expect("a download outcome");
                if matches!(msg, Msg::FileDownload { done: true, .. }) {
                    break msg;
                }
            }
        })
        .await
        .expect("the artifact read reports the HTTP error");
        app.on_msg(result);
        assert_eq!(
            app.hint.as_ref().map(|(text, _)| text.as_str()),
            Some("Download failed: fixture artifact unavailable")
        );

        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("file"));
        key(&mut app, 'f');
        assert!(
            app.hint.as_ref().is_some_and(|(text, _)| text.starts_with("Invalid file:")),
            "f reaches the picked file"
        );
    }

    #[tokio::test]
    async fn c_opens_the_threads_agent_sign_in_over_the_thread() {
        let mut app = test_app();
        hello(&mut app);
        let work = json!([{"id": "i", "title": "Fix login", "status": "needsYou", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let request = json!({"kind": "agent", "status": "pending", "title": "Claude", "backend": "claude"});
        let data = json!({"connectionRequest": request, "thread": {"id": "thread-1"}, "task": "i"});
        let entry = json!({"id": "sign", "botId": "a", "seq": 1, "kind": "notice", "turn": 1, "data": data});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": entry})));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);

        app.on_msg(Msg::ReplayStarted);
        app.on_key(KeyEvent::from(KeyCode::Char('C')));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "a replayed request cannot open sign-in");
        app.on_msg(Msg::ReplayComplete);
        app.on_key(KeyEvent::from(KeyCode::Char('C')));
        let n = app.overlays.len();
        assert!(matches!(app.overlays.last(), Some(Overlay::Agent(a)) if a.backend == "claude"), "the agent's sign-in");
        assert!(matches!(app.overlays.get(n - 2), Some(Overlay::Thread(_))), "over the thread");
    }

    #[tokio::test]
    async fn a_plans_start_card_answers_with_the_card_keys_and_its_links_open_their_threads() {
        let mut app = test_app();
        hello(&mut app);
        let work = json!([{"id": "p", "title": "Plan login", "status": "needsYou", "thread": "thread-p", "talk": true,
                "kind": "plan", "started": ["w"]},
            {"id": "w", "title": "Fix login", "status": "working", "thread": "thread-w", "talk": true,
                "fromPlan": {"task": "p", "version": 1}}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let card = json!({"id": "start", "botId": "thread-p", "seq": 1, "rev": 1, "kind": "notice", "turn": 1,
            "data": {"decision": true, "status": "pending", "question": "Start working on this plan?",
                "choices": ["Start working", "Not yet"], "planStart": {"version": 1}}});
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": 1, "thread": "thread-p", "entry": card})));
        let plan = app.bots["a"].work[0].clone();
        app.open_thread("a", &plan);
        key(&mut app, '1');
        assert_eq!(app.answering.get("start").map(String::as_str), Some("Start working"), "in the plan thread");

        // `l` picks its working thread's line, ↵ opens it over the plan, esc comes back.
        key(&mut app, 'l');
        assert_eq!(sheet(&app).link, Some(0));
        key(&mut app, 'l');
        assert_eq!(sheet(&app).link, Some(0), "one link: round to it again");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).task, "w");
        assert!(matches!(app.overlays.first(), Some(Overlay::Thread(s)) if s.task == "p" && s.link.is_none()));
        // From the working thread, its plan.
        key(&mut app, 'l');
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(sheet(&app).task, "p");
        assert_eq!(app.overlays.len(), 3);
    }
}
