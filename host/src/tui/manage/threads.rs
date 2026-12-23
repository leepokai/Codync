//! A task's thread, opened from its row on the Details page: its thread's own transcript (everything the thread did,
//! whatever session it was in), what the thread put in the bot's chat as the chat shows it (its cards answer here too;
//! `↵` on a picked one shows it there), and its composer: the user writes to the thread of the bot's own task as to a
//! chat.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};

use super::super::app::{
    After, App, Editor, Entry, Kind, Lead, Overlay, Queued, ThreadItem, WorkTask, card_to_answer, is_shared, picks,
};
use super::super::net::artifacts::ArtifactTo;
use super::scroll::up_from_end;
use super::{Fields, Input, Reply, Submit, ctrl, open_browser};
use crate::analytics::reported::{Link, Reported};
use crate::chat::work::pull::Pull;
use serde::Deserialize as _;

/// Each thread's transcript by thread id, apart from every chat: its entries by `seq`, with the `rev` they came at.
#[derive(Default)]
pub struct ThreadEntries(HashMap<String, BTreeMap<i64, (i64, Entry)>>);

impl ThreadEntries {
    /// Keeps an entry of `thread` (its own bot id when the event names none) once: the higher `rev` wins.
    pub(in crate::tui) fn keep(&mut self, thread: Option<&str>, entry: &Value) {
        let Some((owner, e)) = Entry::parse(entry) else { return };
        let rev = entry["rev"].as_i64().unwrap_or(0);
        let held = self.0.entry(thread.map_or(owner, str::to_owned)).or_default();
        if held.get(&e.seq).is_none_or(|(known, _)| *known <= rev) {
            held.insert(e.seq, (rev, e));
        }
    }

    /// `thread`'s entries, oldest first, without those no list shows ([`Entry::hidden`]).
    pub fn of(&self, thread: &str) -> impl Iterator<Item = &Entry> {
        let held = self.0.get(thread).into_iter().flat_map(|held| held.values().map(|(_, e)| e));
        held.filter(|e| !e.hidden())
    }

    /// The user's messages that wait for their turn in `thread`'s thread, oldest (the next to go) first. What the
    /// thread was told there (its task, another thread's or an outside app's words) is no message of theirs.
    pub fn queued(&self, thread: &str) -> Vec<&Entry> {
        self.of(thread).filter(|e| e.queued() && !e.told()).collect()
    }

    fn forget(&mut self, thread: &str) {
        self.0.remove(thread);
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

/// The transcript of the thread that has or had a task, scrolled from the bottom.
pub struct ThreadSheet {
    pub bot: String,
    /// The task its heading tells of.
    pub task: String,
    pub thread: String,
    pub fetched: Fetched,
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
    pub files: Vec<std::path::PathBuf>,
    /// Files already on the computer: those of a queued message brought back (`E`), sent again by their upload ids.
    pub uploaded: Vec<Value>,
    /// The draft's text as the last recall left it: ↑ there brings back the message before (`recallQueued`).
    pub recalled: Option<String>,
    /// The message on its way to the host and the files that went with it: the draft stays until it is delivered, and
    /// the files come back to the box if it isn't.
    pub sending: Option<(String, Vec<std::path::PathBuf>, Vec<Value>)>,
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
            bot,
            task,
            thread,
            fetched: Fetched::Loading,
            full: false,
            scroll: Cell::default(),
            max_scroll: Cell::default(),
            page: Cell::default(),
            draft: Editor::default(),
            typing: false,
            files: Vec::new(),
            uploaded: Vec::new(),
            recalled: None,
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

    /// What `thread`'s page picks with `tab`, oldest first: what it put in `bot`'s chat, and its conversations.
    pub fn pickable(&self, bot: &str, thread: &str) -> Vec<&Entry> {
        picks(&self.thread_items(bot, thread))
    }

    /// What `s`'s thread put in its bot's chat, and the choice cards of its own transcript (a plan thread's), that
    /// `wanted` takes and the chat's keys act on, as in the chat: the picked one, else the newest.
    fn thread_card(&self, s: &ThreadSheet, wanted: impl Fn(&Entry) -> bool) -> Option<Entry> {
        let own = self.thread_entries.of(&s.thread).filter(|e| e.kind == Kind::Decision);
        let mut cards: Vec<&Entry> = self.shared(&s.bot, &s.thread).into_iter().chain(own).collect();
        cards.sort_by_key(|e| e.created_at);
        card_to_answer(cards.into_iter().filter(|e| wanted(e)), s.pick.as_ref()).cloned()
    }

    /// What `S` sends now on `s`, as in a chat (`next_out`): the thread's next queued message, else its card whose answer
    /// waits.
    pub(in crate::tui) fn next_out_of(&self, s: &ThreadSheet) -> Option<String> {
        let message = self.thread_entries.queued(&s.thread).first().map(|e| e.id.clone());
        message.or_else(|| self.thread_card(s, Entry::answer_waits).map(|card| card.id))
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
            KeyCode::Char('o') if e.settled_request() => {
                let count = self.thread_items(&s.bot, &s.thread).iter().find_map(|item| match item {
                    ThreadItem::Requests(run, _) if run[0].id == e.id => Some(run.len()),
                    _ => None,
                });
                self.toggle_requests(&e.id, count.unwrap_or(1));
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
        if let Some((text, files)) = self.thread_recalls.remove(&task.id) {
            refill(&mut sheet, &text, files);
        }
        self.overlays.push(Overlay::Thread(sheet));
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
        self.sheet("threadEntries", json!({"botId": bot, "threadId": thread}), Reply::ThreadEntries(thread.to_owned()));
    }

    /// The open transcripts load again: a new connection brings none of a thread's entries.
    pub(in crate::tui) fn reload_thread_details(&self) {
        for o in &self.overlays {
            if let Overlay::Thread(s) = o {
                self.fetch_thread(&s.bot, &s.thread);
            }
        }
    }

    /// `threadEntries` answered for `thread`: its entries join what the stream brought. A reload that failed leaves what
    /// the sheet shows.
    pub(in crate::tui) fn thread_fetched(&mut self, thread: &str, answer: Result<&Value, String>) {
        let loaded = answer.map(|v| {
            for entry in v["entries"].as_array().into_iter().flatten() {
                self.thread_entries.keep(Some(thread), entry);
            }
        });
        for o in &mut self.overlays {
            if let Overlay::Thread(s) = o
                && s.thread == thread
            {
                match &loaded {
                    Ok(()) => s.fetched = Fetched::Loaded,
                    Err(e) if matches!(s.fetched, Fetched::Loading) => s.fetched = Fetched::Failed(e.clone()),
                    Err(_) => {}
                }
            }
        }
    }

    /// A bot's box changed from `before` to `now`: the transcript of a thread that no longer works goes, unless it is
    /// being read.
    pub(in crate::tui) fn threads_ended(&mut self, before: &[WorkTask], now: &[WorkTask]) {
        for thread in before.iter().filter(|i| i.status.live()).filter_map(|i| i.thread.as_deref()) {
            let open = self.overlays.iter().any(|o| matches!(o, Overlay::Thread(s) if s.thread == thread));
            if !open && !works(now, thread) {
                self.thread_entries.forget(thread);
            }
        }
    }

    /// `bot`'s box changed: an open transcript whose task another thread took since (tried again, or replaced)
    /// follows that one, so it reads the same attempt its heading and Stop are about.
    pub(in crate::tui) fn follow_threads(&mut self, bot: &str) {
        let Some(work) = self.bots.get(bot).map(|b| b.work.clone()) else { return };
        let mut moved = Vec::new();
        for o in &mut self.overlays {
            if let Overlay::Thread(s) = o
                && s.bot == bot
                && let Some(thread) = work.iter().find(|i| i.id == s.task).and_then(|i| i.thread.clone())
                && thread != s.thread
            {
                moved.push((std::mem::replace(&mut s.thread, thread), s.thread.clone()));
                (s.fetched, s.pick) = (Fetched::Loading, None);
                s.scroll.set(0);
            }
        }
        for (old, new) in moved {
            self.fetch_thread(bot, &new);
            if !works(&work, &old) {
                self.thread_entries.forget(&old);
            }
        }
    }

    /// `send` for `task`'s thread answered: a delivered message leaves the draft, a refused one says why.
    pub(in crate::tui) fn thread_sent(&mut self, task: &str, answer: Result<(), String>) {
        for o in &mut self.overlays {
            if let Overlay::Thread(s) = o
                && s.task == task
                && let Some((sent, files, uploaded)) = s.sending.take()
            {
                if answer.is_err() {
                    s.files.splice(0..0, files);
                    s.uploaded.splice(0..0, uploaded);
                } else if s.draft.text.trim() == sent {
                    s.draft.clear();
                }
            }
        }
        if let Err(error) = answer {
            self.flash(&error);
        }
    }

    /// ↵ in the thread's composer: the draft goes to the task's thread. It waits there behind a running turn,
    /// and reopens a task that ended.
    fn send_to_thread(&mut self, s: &mut ThreadSheet) {
        let text = s.draft.text.trim().to_owned();
        if text.is_empty() && s.files.is_empty() && s.uploaded.is_empty() {
            return;
        }
        if s.sending.is_some() {
            self.flash("Sending…");
            return;
        }
        // ponytail: a new nonce each time, so a send whose answer was lost and is typed again goes twice; keep
        // the nonce with the draft as the chat does if that shows.
        let nonce = uuid::Uuid::new_v4().to_string();
        let mut body = json!({"botId": s.bot, "taskId": s.task, "text": text, "clientNonce": nonce});
        let uploaded = std::mem::take(&mut s.uploaded);
        if !uploaded.is_empty() {
            body["attachments"] = crate::tui::app::upload_ids(Some(&uploaded)).into();
        }
        let files = std::mem::take(&mut s.files);
        self.send_message(body, files.clone(), After::Sheet(Reply::ThreadSent(s.task.clone())));
        s.sending = Some((text, files, uploaded));
        s.scroll.set(0);
    }

    /// `S` and `D` on what waits in the thread, as in a chat: the next goes now, the last message is taken back.
    fn on_thread_queued(&mut self, s: &ThreadSheet, act: Queued) {
        let id = match act {
            Queued::SendNow => self.next_out_of(s),
            Queued::Remove => self.thread_entries.queued(&s.thread).last().map(|e| e.id.clone()),
        };
        self.on_queued(act, json!({"botId": s.bot, "taskId": s.task}), id);
    }

    /// `E`: the thread's last waiting message comes back to its box to edit.
    fn on_thread_recall(&mut self, s: &ThreadSheet) {
        let last = self.thread_entries.queued(&s.thread).last().map(|e| e.id.clone());
        let draft = !(s.draft.text.trim().is_empty() && s.files.is_empty() && s.uploaded.is_empty());
        self.recall(json!({"botId": s.bot, "taskId": s.task}), last, draft);
    }

    /// A recalled message of `task`'s thread for its page's box. A page closed meanwhile gets it when it opens again
    /// (`open_thread`).
    pub(in crate::tui) fn thread_recalled(&mut self, task: &str, text: &str, files: Vec<Value>) {
        let open = self.overlays.iter_mut().find_map(|o| match o {
            Overlay::Thread(s) if s.task == task => Some(s),
            _ => None,
        });
        match open {
            Some(s) => refill(s, text, files),
            None => {
                self.thread_recalls.insert(task.to_owned(), (text.to_owned(), files));
            }
        }
    }

    /// The thread closes: nothing brings an ended thread's entries any more.
    fn leave_thread(&mut self, s: &ThreadSheet) {
        if !self.bots.get(&s.bot).is_some_and(|b| works(&b.work, &s.thread)) {
            self.thread_entries.forget(&s.thread);
        }
    }

    /// `↵` on a picked line: the thread and what is under it close for the bot's chat at that entry. A card still
    /// waiting is at the chat's end, where the chat's keys answer it; anything else is picked, which brings it on
    /// screen.
    fn show_in_chat(&mut self, s: &ThreadSheet, entry: &str) {
        let pending = self.lane(&s.bot).into_iter().find(|e| e.id == entry).is_none_or(Entry::pending);
        self.leave_thread(s);
        self.overlays.clear();
        self.show_chat(&s.bot, (!pending).then(|| entry.to_owned()));
    }

    /// A key while the thread's composer has the keys.
    fn thread_typing(&mut self, s: &mut ThreadSheet, k: KeyEvent) {
        let newline = k.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT);
        match k.code {
            KeyCode::Esc => s.typing = false,
            KeyCode::Enter if newline => s.draft.insert("\n"),
            KeyCode::Char('j') if ctrl(k) => s.draft.insert("\n"),
            KeyCode::Enter => self.send_to_thread(s),
            KeyCode::Backspace if s.draft.text.is_empty() => {
                if s.files.pop().is_none() {
                    s.uploaded.pop();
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
    }

    pub(in crate::tui) fn thread_key(&mut self, mut s: ThreadSheet, k: KeyEvent) -> Option<Overlay> {
        let task = s.task(self).cloned();
        // A task that stopped taking messages (it was dropped, or started again elsewhere) takes no more keys.
        let talks = task.as_ref().is_some_and(|i| i.talk);
        s.typing &= talks;
        if s.typing {
            self.thread_typing(&mut s, k);
            return Some(Overlay::Thread(s));
        }
        let live = task.clone().filter(|i| i.status.live());
        if self.thread_card_key(&mut s, k, talks) {
            return Some(Overlay::Thread(s));
        }
        let links = self.thread_links(&s);
        match k.code {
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
            KeyCode::Char('P') if task.as_ref().is_some_and(WorkTask::is_plan) => {
                if task.as_ref().is_some_and(|t| t.plan_doc.is_some()) {
                    let (bot, plan) = (s.bot.clone(), s.task.clone());
                    self.overlays.push(Overlay::Thread(s));
                    self.open_plan(&bot, &plan);
                    return None;
                }
                self.flash("No plan saved yet");
            }
            KeyCode::Enter if s.pick.is_some() => {
                let Some(entry) = s.pick.clone() else { return Some(Overlay::Thread(s)) };
                let lead = self.thread_items(&s.bot, &s.thread).iter().find_map(|item| match item {
                    ThreadItem::Conversation(run) if run[0].id == entry => Lead::of(run),
                    _ => None,
                });
                match lead {
                    // The page stays with no conversation to open: what it settled on shows here.
                    Some(lead) if !self.leads_away(&lead) => {
                        self.follow(lead);
                        return Some(Overlay::Thread(s));
                    }
                    Some(lead) => {
                        self.leave_thread(&s);
                        self.overlays.clear();
                        self.follow(lead);
                    }
                    None => self.show_in_chat(&s, &entry),
                }
                return None;
            }
            KeyCode::Esc if s.pick.is_some() => s.pick = None,
            // `C`: its agent's sign-in, the picked one, else the newest.
            KeyCode::Char('C') => {
                let request = self.thread_card(&s, |e| e.data["connectionRequest"]["status"] == "pending");
                self.overlays.push(Overlay::Thread(s));
                self.open_connection_of(request.as_ref());
                return None;
            }
            KeyCode::Char('i') | KeyCode::Enter if talks => s.typing = true,
            KeyCode::Char('S') => self.on_thread_queued(&s, Queued::SendNow),
            KeyCode::Char('D') => self.on_thread_queued(&s, Queued::Remove),
            KeyCode::Char('E') => self.on_thread_recall(&s),
            KeyCode::Esc | KeyCode::Char('q') => {
                self.leave_thread(&s);
                return None;
            }
            KeyCode::Char('T') => s.full = !s.full,
            // `R`: a new name for it, the phones' Rename (`N` denies a card).
            KeyCode::Char('R') if let Some(task) = task.as_ref().filter(|t| self.renames(t)) => {
                let fields = rename_fields(s.bot.clone(), task);
                self.overlays.push(Overlay::Thread(s));
                self.overlays.push(Overlay::Fields(Box::new(fields)));
                return None;
            }
            // `p`: its pull request, in the browser.
            KeyCode::Char('p') => {
                if let Some(pr) = s.pr(task.as_ref())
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
                if let Some(task) = live {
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
    /// The user may rename `task` here: the host takes `renameWork` (`hello.renameThreads`) and doesn't refuse it for
    /// this one (`WorkTask::can_rename`).
    pub(in crate::tui) fn renames(&self, task: &WorkTask) -> bool {
        self.rename_threads && task.can_rename(self.routine_runs_talk)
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
    use super::super::super::app::{Focus, Msg, test_app};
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
        app.thread_fetched("thread-1", Ok(&fetched));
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
        app.thread_fetched("thread-1", Err("the computer is unreachable".into()));
        assert_eq!(fetched(&app), "failed");
        key(&mut app, 'r');
        assert_eq!(fetched(&app), "loading", "r tries again");
        app.thread_fetched("thread-1", Ok(&json!({"entries": []})));
        app.thread_fetched("thread-1", Err("offline".into()));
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

    #[tokio::test]
    async fn r_renames_a_routines_run_only_where_the_host_does_and_another_bots_request_never() {
        let mut app = test_app();
        let task = |id: &str, source: Value| {
            let thread = format!("thread-{id}");
            json!({"id": id, "title": "Digest", "status": "done", "thread": thread, "source": source})
        };
        let work = [
            task("own", Value::Null),
            task("run", json!({"kind": "routine", "id": "r"})),
            task("asked", json!({"kind": "request", "id": "mika"})),
        ];
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        // The tasks whose thread page opens the name field on `R`, on a host that says `hello`.
        let mut renamed = |hello: Value| -> Vec<String> {
            app.on_msg(Msg::Reply(After::Hello, Ok(hello)));
            let mut work = app.bots["a"].work.clone();
            work.retain(|task| {
                app.overlays.clear();
                app.open_thread("a", task);
                key(&mut app, 'R');
                matches!(app.overlays.last(), Some(Overlay::Fields(_)))
            });
            work.into_iter().map(|task| task.id).collect()
        };
        assert_eq!(renamed(json!({"version": "2.60.0", "renameThreads": true})), ["own"], "it refuses the others");
        let talks = json!({"version": "2.63.0", "renameThreads": true, "routineRunsTalk": true});
        assert_eq!(renamed(talks), ["own", "run"]);
    }

    /// The open transcript's sheet.
    fn sheet(app: &App) -> &ThreadSheet {
        match app.overlays.last() {
            Some(Overlay::Thread(s)) => s,
            _ => panic!("no transcript is open"),
        }
    }

    #[tokio::test]
    async fn a_recalled_thread_message_fills_its_page_box_even_once_the_page_closed() {
        use super::super::super::app::After;
        let mut app = test_app();
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        let to = json!({"botId": "a", "taskId": "i", "entryId": "q"});
        let back = |text: &str, file: &str| Ok(json!({"text": text, "attachments": [{"id": file, "name": "a.png"}]}));
        app.on_msg(Msg::Reply(After::Recalled(to.clone()), back("two", "u2")));
        assert_eq!(sheet(&app).draft.text, "two");
        assert_eq!(sheet(&app).recalled.as_deref(), Some("two"), "↑ again asks for the one before");
        assert!(sheet(&app).typing);
        app.overlays.clear();
        app.on_msg(Msg::Reply(After::Recalled(to), back("one", "u1")));
        app.open_thread("a", &own);
        assert_eq!(sheet(&app).draft.text, "one", "kept for the page while it was closed");
        assert_eq!(sheet(&app).uploaded, [json!({"id": "u1", "name": "a.png"})], "its file goes again by id");
    }

    #[tokio::test]
    async fn a_file_dropped_while_writing_to_a_thread_goes_with_the_next_message() {
        let mut app = test_app();
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true,
            "talkFiles": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        key(&mut app, 'i');
        let file = std::env::temp_dir().join(format!("codync-thread-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&file, b"png").expect("written");
        let path = file.display().to_string();
        app.on_paste(&path);
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file), "attached, not typed");
        assert_eq!(sheet(&app).draft.text, "");
        app.on_key(KeyEvent::from(KeyCode::Backspace));
        assert!(sheet(&app).files.is_empty(), "⌫ on an empty draft drops it");
        app.on_paste(&path);
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let sending = |app: &App| sheet(app).sending.as_ref().map(|(text, files, _)| (text.clone(), files.len()));
        assert_eq!(sending(&app), Some((String::new(), 1)), "a file alone is a message, out of the box");
        app.thread_sent("i", Err("refused".into()));
        assert_eq!(sheet(&app).files, std::slice::from_ref(&file), "refused: it comes back to the box");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        app.on_paste(&path);
        app.thread_sent("i", Ok(()));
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
        assert_eq!(sheet(&app).sending.as_ref().map(|(text, ..)| text.as_str()), Some("also q"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(hint(&mut app), "Sending…", "one at a time");
        app.thread_sent("i", Err("\"Fix login\" hasn't started yet".into()));
        assert_eq!(hint(&mut app), "\"Fix login\" hasn't started yet");
        assert_eq!(sheet(&app).draft.text, "also q", "refused: the words stay");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        app.thread_sent("i", Ok(()));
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
        app.thread_fetched("thread-1", Ok(&json!({"entries": []})));
        // Tried again elsewhere, or replaced: a new thread has the task now.
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work("thread-2")}})));
        assert_eq!(sheet(&app).thread, "thread-2");
        assert!(matches!(sheet(&app).fetched, Fetched::Loading), "its transcript loads");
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
    }

    #[tokio::test]
    async fn what_a_thread_asked_another_bot_opens_their_conversation() {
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
        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("ask"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.overlays.is_empty());
        assert_eq!(app.selected.as_deref(), Some("c"));

        // The answer it got leads there too, to the question it answers.
        let said = |id: &str, seq: i64| {
            json!({"type": "entry", "entry": {"id": id, "botId": "c", "seq": seq, "rev": seq + 1, "kind": "agent",
                "turn": 1, "data": {"text": "Is it safe?", "final": true}}})
        };
        app.on_msg(Msg::Event(said("q", 1)));
        app.on_msg(Msg::Event(said("card", 2)));
        app.open_thread("a", &own);
        let step = json!({"id": "step", "botId": "thread-1", "seq": 2, "rev": 3, "kind": "tool", "turn": 1,
            "createdAt": 1, "data": {"title": "cargo test"}});
        let link = json!({"id": "c", "name": "Reviewer", "incoming": true, "status": "completed"});
        let answer = json!({"id": "answer", "botId": "thread-1", "seq": 3, "rev": 4, "kind": "user", "turn": 1,
            "createdAt": 2, "data": {"text": "Reviewer replied: Yes.", "from": "host", "botReply": true,
                "conversation": link, "conversationAnchor": "q"}});
        for entry in [step, answer] {
            app.on_msg(Msg::Event(json!({"type": "threadEntry", "thread": "thread-1", "entry": entry})));
        }
        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("answer"));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((app.selected.as_deref(), app.pick.as_deref()), (Some("c"), Some("q")));

        // What they settled on closes the same capsule, which then opens at its card.
        let settled = json!({"id": "settled", "botId": "thread-1", "seq": 4, "rev": 5, "kind": "user", "turn": 2,
            "createdAt": 3, "data": {"text": "Settled with Reviewer: Yes.", "from": "host", "told": "x",
                "conversationAnchor": "card",
                "conclusion": {"conversation": "c", "from": "Reviewer", "text": "Yes."}}});
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "thread": "thread-1", "entry": settled})));
        app.open_thread("a", &own);
        app.on_key(KeyEvent::from(KeyCode::Tab));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((app.selected.as_deref(), app.pick.as_deref()), (Some("c"), Some("card")));
        assert!(app.open_cards.contains("card"));

        // With the conversation deleted the page stays: the card opens on it, and what never settled leads nowhere.
        app.open_thread("a", &own);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "deleted": true}})));
        for (capsule, shows) in [("answer", true), ("ask", false)] {
            app.on_key(KeyEvent::from(KeyCode::Tab));
            app.on_key(KeyEvent::from(KeyCode::Enter));
            assert_eq!(sheet(&app).pick.as_deref(), Some(capsule));
            assert_eq!(app.open_cards.contains(capsule), shows, "{capsule}");
        }
    }

    #[tokio::test]
    async fn a_question_and_its_answer_in_one_capsule_open_at_the_question() {
        let mut app = test_app();
        let work = json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "A ⇄ Fix login", "kind": "group",
            "members": ["a", "thread-1"], "conversation": {"level": "allow"}}})));
        for (seq, (id, text)) in (1..).zip([("q", "Which branch?"), ("r", "dev.")]) {
            let said = json!({"id": id, "botId": "c", "seq": seq, "kind": "agent", "turn": seq,
                "data": {"text": text, "final": true}});
            app.on_msg(Msg::Event(json!({"type": "entry", "entry": said})));
        }
        // The row of what it asks its own chat names no message there, the answer's names the question (`ask_chat`).
        let asked = json!({"text": "Asked A",
            "conversation": {"id": "c", "name": "A", "lead": "asked", "incoming": false, "status": "completed"}});
        let answer = json!({"text": "dev.", "from": "host", "relay": true, "conversationAnchor": "q",
            "conversation": {"id": "c", "name": "A", "incoming": true, "status": "completed"}});
        for (seq, (id, kind, data)) in (1..).zip([("asked", "notice", asked), ("answer", "user", answer)]) {
            let entry = json!({"id": id, "botId": "thread-1", "seq": seq, "rev": seq, "kind": kind, "turn": 1,
                "createdAt": seq, "data": data});
            app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": seq, "thread": "thread-1", "entry": entry})));
        }
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);
        app.on_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(sheet(&app).pick.as_deref(), Some("asked"), "one capsule, picked by its first message");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!((app.selected.as_deref(), app.pick.as_deref()), (Some("c"), Some("q")));
    }

    #[tokio::test]
    async fn the_threads_cards_answer_in_the_thread_as_in_the_chat() {
        let mut app = test_app();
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
    }

    #[tokio::test]
    async fn c_opens_the_threads_agent_sign_in_over_the_thread() {
        let mut app = test_app();
        let work = json!([{"id": "i", "title": "Fix login", "status": "needsYou", "thread": "thread-1", "talk": true}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let request = json!({"kind": "agent", "status": "pending", "title": "Claude", "backend": "claude"});
        let data = json!({"connectionRequest": request, "thread": {"id": "thread-1"}, "task": "i"});
        let entry = json!({"id": "sign", "botId": "a", "seq": 1, "kind": "notice", "turn": 1, "data": data});
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": entry})));
        let own = app.bots["a"].work[0].clone();
        app.open_thread("a", &own);

        app.on_key(KeyEvent::from(KeyCode::Char('C')));
        let n = app.overlays.len();
        assert!(matches!(app.overlays.last(), Some(Overlay::Agent(a)) if a.backend == "claude"), "the agent's sign-in");
        assert!(matches!(app.overlays.get(n - 2), Some(Overlay::Thread(_))), "over the thread");
    }

    #[tokio::test]
    async fn a_plans_start_card_answers_with_the_card_keys_and_its_links_open_their_threads() {
        let mut app = test_app();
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
