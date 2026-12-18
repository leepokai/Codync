//! Keys, pastes and the mouse on the main screen and the composer.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;
use serde_json::json;
use std::time::Instant;

use super::super::net::SendMode;
use super::editor::move_line;
use super::{
    After, App, Click, Confirm, ConfirmAct, Editor, Field, Focus, Goto, GroupField, Kind, Mark, NewBotField, Overlay,
    PendingSend, Status, TraceMode, Width, mismatch_text, page, tilde,
};

impl App {
    pub fn on_paste(&mut self, s: &str) {
        if let Some(sh) = self.shell.as_ref().filter(|s| s.exited.is_none()) {
            let _ = sh.input.send(s.as_bytes().to_vec());
            return;
        }
        if matches!(
            self.overlays.last(),
            Some(
                Overlay::MovedThreadDraft(_)
                    | Overlay::Confirm(Confirm { act: ConfirmAct::DiscardMovedThreadDraft, .. })
            )
        ) {
            return;
        }
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        // A file dragged onto the terminal while writing to a thread that takes files: attach it there.
        let takes_files = matches!(self.overlays.last(), Some(Overlay::Thread(sheet))
            if sheet.typing && sheet.task(self).is_some_and(|task| task.talk_files));
        if takes_files
            && let Some(paths) = dropped_files(&s)
            && let Some(Overlay::Thread(sheet)) = self.overlays.last_mut()
        {
            sheet.files.extend(paths);
            return;
        }
        if let Some(Overlay::ProjectFiles(sheet)) = self.overlays.last_mut() {
            sheet.paste(&s);
        } else if let Some(ed) = self.top_editor() {
            ed.insert(&s);
        } else if !self.paste_find(&s)
            && let Some(key) = self.selected.clone()
        {
            self.typing = true;
            self.focus = Focus::Chat;
            // A file dragged onto the terminal pastes its path: attach it.
            if let Some(paths) = dropped_files(&s) {
                self.files.entry(key).or_default().extend(paths);
            } else {
                self.drafts.entry(key.clone()).or_default().insert(&s);
                self.pasted.entry(key).or_default().push(s);
            }
        }
    }

    fn top_editor(&mut self) -> Option<&mut Editor> {
        match self.overlays.last_mut()? {
            Overlay::Goto(g) => Some(&mut g.query),
            Overlay::Help(e) => Some(e),
            Overlay::NewBot(n) => (n.field == NewBotField::Name).then_some(&mut n.name),
            Overlay::Folder(p) => Some(&mut p.query),
            Overlay::Group(g) => match g.field {
                GroupField::Name => Some(&mut g.name),
                GroupField::About => Some(&mut g.about),
                GroupField::Bots | GroupField::Limit(_) => None,
            },
            Overlay::Form(f) => match f.current() {
                Field::Name => Some(&mut f.name),
                Field::Instructions => Some(&mut f.instructions),
                Field::Model => Some(&mut f.model),
                _ => None,
            },
            Overlay::Market(m) => Some(&mut m.query),
            Overlay::Thread(s) if s.typing => Some(&mut s.draft),
            Overlay::Fields(f) => f.current().map(|i| &mut i.ed),
            Overlay::Workflows(sheet) => sheet.text_editor(),
            Overlay::Routine(f) => f.editor(),
            _ => None,
        }
    }

    pub fn on_key(&mut self, k: KeyEvent) {
        if self.shell.is_some() {
            self.shell_key(k);
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('k') {
            if matches!(self.overlays.last(), Some(Overlay::Goto(_))) {
                self.overlays.pop();
            } else {
                self.overlays.push(Overlay::Goto(Goto { query: Editor::default(), filter: 0, cursor: 0 }));
            }
            return;
        }
        if !self.overlays.is_empty() {
            self.overlay_key(k);
            return;
        }
        if k.code == KeyCode::Esc && self.find.is_none() && self.double_esc(Instant::now()) {
            return;
        }
        if self.find.is_some() {
            self.find_key(k);
            return;
        }
        if self.typing {
            self.composer_key(k);
            return;
        }
        self.nav_key(k);
    }

    fn composer_key(&mut self, k: KeyEvent) {
        let newline = k.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT);
        if k.code == KeyCode::Enter && k.kind != KeyEventKind::Press && !newline {
            return;
        }
        let Some(key) = self.selected.clone() else {
            self.typing = false;
            return;
        };
        if self.slash_key(k) || self.capsule_key(k) {
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let reply = self.reply.clone();
        // ↑ recalls in an empty box, or again in one the last recall filled and nothing changed since.
        let untouched =
            self.recalled_text.get(&key).is_some_and(|t| self.drafts.get(&key).is_some_and(|d| &d.text == t));
        let recalls = self.recalls(&key);
        let recalls_stopped = !recalls && self.recalls_stopped(&key);
        let draft = self.drafts.entry(key.clone()).or_default();
        match k.code {
            KeyCode::Esc => self.typing = false,
            KeyCode::Enter if newline => draft.insert("\n"),
            KeyCode::Char('j') if ctrl => draft.insert("\n"),
            KeyCode::Enter => {
                let original = draft.text.clone();
                let text = original.trim().to_owned();
                let files = self.files.get(&key).cloned().unwrap_or_default();
                let uploaded = super::queue::upload_ids(self.uploaded.get(&key));
                if text.is_empty() && files.is_empty() && uploaded.is_empty() {
                    return;
                }
                if files.is_empty() && uploaded.is_empty() && self.built_in_command(&text) {
                    return;
                }
                if let Some(m) = &self.mismatch {
                    // The draft stays; it sends once the update is done.
                    let why = mismatch_text(m, &self.host);
                    self.flash(&why);
                    return;
                }
                if !self.bots.contains_key(&key) {
                    return;
                }
                if self.sends.get(&key).is_some_and(PendingSend::is_busy) {
                    self.flash("Sending…");
                    return;
                }
                let nonce = self
                    .sends
                    .get(&key)
                    .filter(|s| s.text.trim() == text && s.files == files && s.uploaded == uploaded)
                    .map_or_else(|| uuid::Uuid::new_v4().to_string(), |s| s.nonce.clone());
                self.chat_scroll = 0;
                let mut body = json!({"botId": key, "text": text, "clientNonce": nonce});
                if !uploaded.is_empty() {
                    body["attachments"] = json!(uploaded);
                }
                if let Some(reply) = reply {
                    body["replyTo"] = reply.into();
                }
                if let Some(pasted) = self.pasted.get(&key).filter(|p| !p.is_empty()) {
                    body["pasted"] = json!(pasted);
                }
                let after = After::Sent { key: key.clone(), nonce: nonce.clone(), epoch: self.mirror_epoch };
                let task = self.send_message(SendMode::Normal, body, files.clone(), after);
                let receipt = if self.send_receipt_ready && self.replay_sends.is_none() {
                    super::SendReceiptCheck::Direct(self.send_receipt_connection)
                } else {
                    super::SendReceiptCheck::Unverified
                };
                self.sends
                    .insert(key, PendingSend { text: original, files, uploaded, nonce, task: Some(task), receipt });
                self.flash("Sending… Your draft stays here until delivered.");
            }
            KeyCode::Backspace if draft.text.is_empty() => {
                if self.files.get_mut(&key).and_then(Vec::pop).is_none()
                    && let Some(uploaded) = self.uploaded.get_mut(&key)
                {
                    uploaded.pop();
                }
            }
            KeyCode::Char('c') if ctrl => {
                if draft.text.is_empty() {
                    self.flash("esc then s stops the bot");
                } else {
                    draft.clear();
                }
            }
            // ↑ in an empty box brings back the last queued message (again: the one before), else scrolls.
            KeyCode::Up if (draft.text.is_empty() || untouched) && recalls => self.recall_last(),
            // Right after a Stop, ↑ in the empty box brings back the message it interrupted.
            KeyCode::Up if draft.text.is_empty() && recalls_stopped => self.recall_stopped(),
            KeyCode::Up if draft.text.is_empty() => self.scroll_chat(1),
            KeyCode::Down if draft.text.is_empty() => self.scroll_chat(-1),
            KeyCode::PageUp => self.scroll_chat(page(self.chat_height)),
            KeyCode::PageDown => self.scroll_chat(-page(self.chat_height)),
            KeyCode::Up => move_line(draft, -1),
            KeyCode::Down => move_line(draft, 1),
            _ => {
                draft.key(k);
            }
        }
        self.keep_off_capsule();
        self.slash_reopen();
        self.slash_typed();
    }

    pub(super) fn scroll_chat(&mut self, delta: isize) {
        self.chat_scroll = self.chat_scroll.saturating_add_signed(delta);
    }

    pub(super) fn scroll_trace(&mut self, delta: isize) {
        self.trace_scroll = self.trace_scroll.saturating_add_signed(delta);
    }

    fn nav_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let half = page(self.chat_height) / 2;
        let narrow = self.width == Width::Narrow;
        let roster_page = narrow && !self.chat_page;
        if self.pick.is_some() && self.pick_key(k) {
            return;
        }
        match k.code {
            KeyCode::Char('c') if ctrl => self.flash("q quits"),
            KeyCode::Char('d') if ctrl => self.scroll_focused(-half),
            KeyCode::Char('u') if ctrl => self.scroll_focused(half),
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('C') => self.open_connection(),
            KeyCode::Char('F') => self.retry_or_continue(),
            KeyCode::Char('I') if self.offers_install() => self.install_host(),
            KeyCode::Char('I') if self.bot().is_some_and(|b| b.lead) => self.overlays.push(Overlay::LeadAgent(0)),
            KeyCode::Char('?') => self.overlays.push(Overlay::Help(Editor::default())),
            KeyCode::Char('/') if !roster_page => self.open_find(),
            KeyCode::Char('f') if ctrl && !roster_page => self.open_find(),
            KeyCode::Char('!') => self.jump(Mark::Need),
            KeyCode::Char('u') => self.jump(Mark::Unread),
            KeyCode::Char('[') => self.move_bot(-1),
            KeyCode::Char(']') => self.move_bot(1),
            KeyCode::Up if k.modifiers.contains(KeyModifiers::ALT) => self.move_section(-1),
            KeyCode::Down if k.modifiers.contains(KeyModifiers::ALT) => self.move_section(1),
            KeyCode::Char('K') => self.reorder_bot(-1),
            KeyCode::Char('J') => self.reorder_bot(1),
            KeyCode::Char(c @ '1'..='9') => {
                let i = (c as usize) - ('1' as usize);
                // Only a card the bot waits on, or the picked one: a choice card left open by an idle bot keeps its
                // F-keys, so 1–9 still jump to a bot.
                let waits = self.bot().is_some_and(|b| b.status == Status::NeedsYou);
                let pending = self
                    .pending()
                    .filter(|e| !roster_page && (waits || self.pick.as_ref() == Some(&e.id)))
                    .map(|e| (e.id.clone(), e.answer_options()));
                match pending {
                    Some((entry, opts)) if !opts.is_empty() => {
                        if let Some(option) = opts.get(i) {
                            self.answer(&entry, option);
                        }
                    }
                    _ => {
                        if let Some(id) = self.stop_at(i) {
                            self.select(&id);
                        }
                    }
                }
            }
            KeyCode::F(n @ 1..=12) if !roster_page => {
                if let Some((id, option)) = self
                    .pending_of(Kind::Decision)
                    .and_then(|e| e.choices().get(usize::from(n - 1)).cloned().map(|option| (e.id.clone(), option)))
                {
                    self.answer(&id, &option);
                }
            }
            KeyCode::Char(c @ ('y' | 'a' | 'n' | 'N'))
                if !roster_page && self.pending_of(Kind::Permission).is_some() =>
            {
                self.answer_kind(c);
            }
            // A folder trust card, while it's open: before pin and new bot.
            KeyCode::Char(c @ ('y' | 'n')) if !roster_page && self.open_folder_trust().is_some() => {
                self.answer_folder_trust(c == 'y');
            }
            // The chat's offer to use the project's agent settings, while it's open: before pin and new bot.
            KeyCode::Char(c @ ('p' | 'n')) if !roster_page && self.open_project_offer().is_some() => {
                self.answer_project_offer(c == 'p');
            }
            KeyCode::Char('n') => self.new_bot(),
            KeyCode::Char('m') => self.new_group(),
            KeyCode::Char('i') if !roster_page => self.start_typing(),
            KeyCode::Enter => {
                if roster_page || self.focus == Focus::Roster {
                    if self.selected.is_some() {
                        self.chat_page = true;
                        self.focus = Focus::Chat;
                        self.start_typing();
                    }
                } else {
                    self.start_typing();
                }
            }
            KeyCode::Esc | KeyCode::Backspace => {
                if self.trace == TraceMode::Full {
                    self.trace = TraceMode::Off;
                    self.focus = Focus::Chat;
                } else if self.reply.is_some() {
                    self.reply = None;
                } else if self.leave_conversation() {
                } else if narrow && self.chat_page {
                    self.chat_page = false;
                    self.focus = Focus::Roster;
                } else if self.focus == Focus::Trace {
                    self.focus = Focus::Chat;
                }
            }
            KeyCode::Tab | KeyCode::BackTab => self.cycle_focus(k.code == KeyCode::BackTab),
            KeyCode::Char('h') | KeyCode::Left => self.focus_side(-1),
            KeyCode::Char('l') | KeyCode::Right => self.focus_side(1),
            KeyCode::Char('j') | KeyCode::Down => self.line(1),
            KeyCode::Char('k') | KeyCode::Up => self.line(-1),
            KeyCode::PageDown => self.scroll_focused(-page(self.chat_height)),
            KeyCode::PageUp => self.scroll_focused(page(self.chat_height)),
            KeyCode::Char('g') | KeyCode::Home => {
                if self.focus == Focus::Trace {
                    self.trace_scroll = 0;
                } else {
                    self.chat_scroll = usize::MAX / 2;
                }
            }
            KeyCode::Char('G') | KeyCode::End => {
                if self.focus == Focus::Trace {
                    self.trace_scroll = usize::MAX / 2;
                } else {
                    self.chat_scroll = 0;
                }
            }
            KeyCode::Char('{') => self.step_turn(-1),
            KeyCode::Char('}') => self.step_turn(1),
            KeyCode::Char('>') => self.toggle_steps(),
            KeyCode::Char('t') => {
                self.trace = if self.trace == TraceMode::Pane { TraceMode::Off } else { TraceMode::Pane };
                if self.trace == TraceMode::Off && self.focus == Focus::Trace {
                    self.focus = Focus::Chat;
                }
                if self.width == Width::Narrow || self.width == Width::Mid {
                    self.trace = if self.trace == TraceMode::Off { TraceMode::Off } else { TraceMode::Full };
                }
            }
            KeyCode::Char('T') => {
                self.trace = if self.trace == TraceMode::Full { TraceMode::Off } else { TraceMode::Full };
                self.focus = if self.trace == TraceMode::Full { Focus::Trace } else { Focus::Chat };
            }
            KeyCode::Char('o') => {
                let Some(id) = self.selected.clone() else { return };
                // The newest turn in this lane that did something.
                self.trace_turn = self
                    .lane(&id)
                    .into_iter()
                    .filter(|e| matches!(e.kind, Kind::Tool | Kind::Plan))
                    .map(|e| e.turn)
                    .max();
                self.trace_scroll = 0;
                if self.trace == TraceMode::Off {
                    self.trace = if matches!(self.width, Width::Narrow | Width::Mid) {
                        TraceMode::Full
                    } else {
                        TraceMode::Pane
                    };
                }
                self.focus = Focus::Trace;
            }
            KeyCode::Char('f') => self.open_workflows(),
            // On a fallback, the chat's own agent again (the key hint says so); else the compact roster.
            KeyCode::Char('b') if !roster_page && self.bot().is_some_and(super::Bot::on_fallback) => {
                if let Some(id) = self.selected.clone() {
                    self.switch_back(&id, None);
                }
            }
            KeyCode::Char('b') => self.compact = !self.compact,
            KeyCode::Char('U') => self.overlays.push(Overlay::Usage(0)),
            KeyCode::Char('M') => self.open_memory(),
            // `B` is the same page from the chat, where the line over the composer names it.
            KeyCode::Char('R' | 'B') => self.open_details(),
            KeyCode::Char('O') => self.open_computer(),
            KeyCode::Char('L') => self.open_library(),
            KeyCode::Char('A') => self.open_market(),
            KeyCode::Char('r' | 'v') if !roster_page && self.selected.is_some() => {
                self.chat_page = true;
                self.focus = Focus::Chat;
                self.step_pick(0);
            }
            KeyCode::Char('P') => self.open_pair(),
            KeyCode::Char('N') => self.open_network(),
            KeyCode::Char('s') => {
                if let Some(b) = self.bot() {
                    if matches!(b.status, Status::Working | Status::NeedsYou) {
                        let id = b.id.clone();
                        self.call("stop", json!({"botId": id}), After::Nothing);
                        self.flash("Stopping…");
                    } else {
                        // A turn waiting for a limit to reset is the one to stop.
                        let id = b.id.clone();
                        if !self.cancel_resend(&id) {
                            self.flash("Not working right now");
                        }
                    }
                }
            }
            KeyCode::Char('S') => self.steer_next(),
            KeyCode::Char('D') => self.unqueue_last(),
            KeyCode::Char('Y') => self.recall_last(),
            KeyCode::Char('X') => self.ask_stop_work(),
            // A conversation of two bots can't be deleted, pinned or made the lead from here.
            KeyCode::Char('*' | 'x' | 'p') if self.bot().is_some_and(|b| b.conversation) => {}
            KeyCode::Char('*') => self.make_lead(),
            KeyCode::Char('x') => {
                // An older host keeps its lead.
                let kept = self.bot().is_some_and(|b| b.lead) && !self.lead_choice_supported();
                if let Some(b) = self.bot().filter(|_| !kept) {
                    let (detail, note) = if b.group {
                        ("Its conversation goes away.".into(), "Its bots stay.".into())
                    } else {
                        (
                            "Its conversation and settings go away.".into(),
                            format!("Files in {} stay where they are.", tilde(&b.cwd, &self.home)),
                        )
                    };
                    let c = Confirm {
                        title: format!("Delete {}?", b.name),
                        detail,
                        note,
                        button: "Delete",
                        act: ConfirmAct::Delete(b.id.clone()),
                    };
                    self.overlays.push(Overlay::Confirm(c));
                }
            }
            KeyCode::Char('e') => self.edit_bot(),
            KeyCode::Char('p') => {
                if !self.hidden_selected()
                    && let Some(b) = self.bot()
                {
                    let (id, pinned) = (b.id.clone(), !b.pinned);
                    self.call("updateBot", json!({"id": id, "pinned": pinned}), After::Nothing);
                }
            }
            KeyCode::Char('w') => self.ask_section(),
            KeyCode::Char('W') => self.ask_rename_section(),
            KeyCode::Char('E') => self.open_all_work(),
            KeyCode::Char('z') => self.toggle_section(),
            KeyCode::Char('H') => self.unhide(),
            KeyCode::Char('c') => self.copy_last(),
            _ => {}
        }
    }

    // ---------- mouse ----------

    pub fn on_mouse(&mut self, m: MouseEvent) {
        let at = Position::new(m.column, m.row);
        match m.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let d: isize = if m.kind == MouseEventKind::ScrollUp { -3 } else { 3 };
                if self.hits.trace.contains(at) {
                    self.scroll_trace(d);
                } else if self.hits.chat.contains(at) {
                    self.scroll_chat(-d);
                } else if self.hits.roster.contains(at) {
                    self.move_bot(d.signum());
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let hit = self.hits.clicks.iter().rev().find(|(r, _)| r.contains(at)).map(|(_, c)| c.clone());
                match hit {
                    Some(Click::LeadAgent) => self.overlays.push(Overlay::LeadAgent(0)),
                    Some(Click::Bot(id)) => {
                        if !self.go_to_bot(&id) {
                            return;
                        }
                        if matches!(self.overlays.last(), Some(Overlay::Goto(_))) {
                            self.overlays.pop();
                            self.close_thread_overlays();
                        }
                        self.focus = Focus::Roster;
                        if self.width == Width::Narrow {
                            self.chat_page = true;
                            self.focus = Focus::Chat;
                        }
                    }
                    Some(Click::Option { entry, option }) => self.answer(&entry, &option),
                    Some(Click::Filter(i)) => {
                        if let Some(Overlay::Goto(g)) = self.overlays.last_mut() {
                            g.filter = i;
                            g.cursor = 0;
                        } else {
                            self.overlays.push(Overlay::Goto(Goto { query: Editor::default(), filter: i, cursor: 0 }));
                        }
                    }
                    Some(Click::Composer) => self.start_typing(),
                    Some(Click::Steps) => self.toggle_steps(),
                    Some(Click::Conversation(id)) => self.open_conversation(&id),
                    Some(Click::ThreadAsk { bot, task }) => self.open_thread_ask(&bot, &task),
                    Some(Click::DevServers) => self.open_dev_servers(),
                    Some(Click::Section(name)) => {
                        self.click_section(&name);
                        self.focus = Focus::Roster;
                    }
                    Some(Click::Hidden) => {
                        self.click_hidden();
                        self.focus = Focus::Roster;
                    }
                    None => {
                        if self.overlays.is_empty() {
                            if self.hits.trace.contains(at) {
                                self.focus = Focus::Trace;
                            } else if self.hits.chat.contains(at) {
                                self.focus = Focus::Chat;
                            } else if self.hits.roster.contains(at) {
                                self.focus = Focus::Roster;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Paths a terminal pastes for dropped files (shell-escaped, quoted or `file://`), when every one is a file.
fn dropped_files(s: &str) -> Option<Vec<std::path::PathBuf>> {
    let words = if cfg!(windows) { windows_words(s.trim())? } else { shlex::split(s.trim())? };
    let paths: Vec<std::path::PathBuf> = words
        .into_iter()
        .map(|p| match p.strip_prefix("file://") {
            Some(url) => url.replace("%20", " "),
            None => p,
        })
        .map(std::path::PathBuf::from)
        .collect();
    (!paths.is_empty() && paths.iter().all(|p| p.is_absolute() && p.is_file())).then_some(paths)
}

/// How Windows terminals paste paths: as they are, one with spaces in double quotes. A backslash is part of the path,
/// not an escape as in a Unix shell. `None` for an unclosed quote.
fn windows_words(s: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quoted) = (vec![], String::new(), false);
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    (!quoted).then_some(words)
}

#[cfg(test)]
mod windows_paste_tests {
    #[test]
    fn windows_paths_keep_their_backslashes_and_quoted_spaces() {
        let words = super::windows_words(r#"C:\Users\me\a.png "C:\My Files\b c.txt""#);
        assert_eq!(words, Some(vec![r"C:\Users\me\a.png".to_owned(), r"C:\My Files\b c.txt".to_owned()]));
        assert_eq!(super::windows_words(r#""C:\open"#), None);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    // Terminals escape dropped paths the way Unix shells do.
    #[test]
    fn dropped_paths_are_files_only() {
        let dir = std::env::temp_dir().join(format!("codync-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let a = dir.join("a b.txt");
        std::fs::write(&a, "x").expect("write");
        let esc = a.to_string_lossy().replace(' ', "\\ ");
        assert_eq!(dropped_files(&esc), Some(vec![a.clone()]));
        assert_eq!(dropped_files(&format!("'{}'", a.display())), Some(vec![a.clone()]));
        assert_eq!(dropped_files(&format!("file://{}", a.to_string_lossy().replace(' ', "%20"))), Some(vec![a]));
        assert_eq!(dropped_files(&dir.to_string_lossy()), None);
        assert_eq!(dropped_files("hello world"), None);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}
