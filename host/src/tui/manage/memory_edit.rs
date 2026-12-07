//! The user's own edits on the memory sheet, through the host's edit methods: a fact's line (add, change, forget,
//! move into a note), a layer's whole `MEMORY.md`, and a note (new, edit, rename, delete, bring back a version). An edit over a file that changed
//! meanwhile comes back as a conflict: the editor stays open with what the user typed, over the file as it is now.

use super::super::app::{App, Confirm, ConfirmAct, Editor, Overlay};
use super::super::l10n::tr;
use super::{Fields, Input, MemoryMode, MemorySheet, Reply, Scroll, Submit, s};
use codync_mem::files::MAIN;
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

pub struct MemoryEdit {
    pub bot: String,
    /// The layer: what the user's bots share, or the bot's own.
    pub shared: bool,
    pub op: EditOp,
}

pub enum EditOp {
    /// A new line (`None`) or a change to this one.
    Line(Option<String>),
    /// This line moved word for word to the end of a note.
    Move(String),
    NewNote,
    /// The layer's `MEMORY.md` as a whole, over the content with hash `base`.
    Main {
        base: Option<String>,
    },
    /// A note's description and body, over the content with hash `base`.
    Note {
        file: String,
        base: Option<String>,
    },
    Rename {
        file: String,
        base: Option<String>,
    },
}

/// A note as the sheet knows it: from the list or from the open note.
pub(super) struct NoteRef {
    pub name: String,
    pub shared: bool,
    pub hash: Option<String>,
}

impl NoteRef {
    pub fn of(v: &Value, name_key: &str) -> Self {
        Self {
            name: s(v, name_key),
            shared: v["shared"] == true,
            hash: v["hash"].as_str().filter(|h| !h.is_empty()).map(str::to_owned),
        }
    }
}

fn input(name: &str, label: &str, multiline: bool, placeholder: &str, text: &str) -> Input {
    Input {
        name: name.into(),
        label: label.into(),
        secret: false,
        required: name != "body",
        multiline,
        placeholder: placeholder.into(),
        ed: Editor::with(text),
    }
}

fn fields(title: String, note: &str, inputs: Vec<Input>, edit: MemoryEdit) -> Fields {
    Fields {
        title,
        note: note.into(),
        choices: vec![],
        choice: 0,
        inputs,
        cursor: 0,
        error: None,
        saving: false,
        submit: Submit::Memory(edit),
    }
}

/// A fact's line to add (`old` none) or change.
pub(super) fn line_fields(bot: &str, shared: bool, old: Option<&str>) -> Fields {
    let title = if old.is_some() { "Edit line" } else { "Add a line" };
    let edit = MemoryEdit { bot: bot.into(), shared, op: EditOp::Line(old.map(str::to_owned)) };
    fields(
        title.into(),
        "One short fact. ↵ saves.",
        vec![input("line", "Line", false, "", old.unwrap_or_default())],
        edit,
    )
}

/// A fact's line to move into a note, by the note's name.
pub(super) fn move_fields(bot: &str, shared: bool, line: &str) -> Fields {
    let edit = MemoryEdit { bot: bot.into(), shared, op: EditOp::Move(line.into()) };
    fields("Move to a note".into(), line, vec![input("to", "Note", false, "my-app/decisions.md", "")], edit)
}

/// A note to write: a new one (`file` none, named here) or one as fetched (`detail`, `memoryFile`'s answer).
pub(super) fn note_fields(bot: &str, shared: bool, detail: Option<&Value>) -> Fields {
    let mut inputs = Vec::new();
    let (title, op) = if let Some(d) = detail {
        (s(d, "file"), EditOp::Note { file: s(d, "file"), base: d["hash"].as_str().map(str::to_owned) })
    } else {
        inputs.push(input("file", "Name", false, "my-app/decisions.md", ""));
        (tr("New note").into_owned(), EditOp::NewNote)
    };
    let text = |k: &str| detail.and_then(|d| d[k].as_str()).unwrap_or_default();
    inputs.push(input("description", "Description", false, "When the bot should read it", text("description")));
    inputs.push(input("body", "Note", true, "", text("body")));
    let edit = MemoryEdit { bot: bot.into(), shared, op };
    fields(title, "⇧↵ new line, ↵ saves.", inputs, edit)
}

/// A layer's whole `MEMORY.md`, as fetched (`detail`, `memoryFile`'s answer).
fn main_fields(bot: &str, detail: &Value) -> Fields {
    let edit = MemoryEdit {
        bot: bot.into(),
        shared: detail["shared"] == true,
        op: EditOp::Main { base: detail["hash"].as_str().map(str::to_owned) },
    };
    let content = detail["content"].as_str().unwrap_or_default();
    fields(MAIN.into(), "⇧↵ new line, ↵ saves.", vec![input("body", "Content", true, "", content)], edit)
}

/// A note's new name.
pub(super) fn rename_fields(bot: &str, note: NoteRef) -> Fields {
    let edit = MemoryEdit {
        bot: bot.into(),
        shared: note.shared,
        op: EditOp::Rename { file: note.name.clone(), base: note.hash },
    };
    fields(note.name.clone(), "↵ saves.", vec![input("to", "Name", false, "my-app/decisions.md", &note.name)], edit)
}

/// `name` as a note's file name: `.md` added when left off.
fn note_name(name: &str) -> String {
    let name = name.trim();
    let named = std::path::Path::new(name).extension().is_some_and(|e| e == "md");
    if named { name.to_owned() } else { format!("{name}.md") }
}

/// What a save says: the weightiest of the host's warnings, if any.
fn saved_note(warnings: &Value) -> &'static str {
    let has = |code: &str| warnings.as_array().is_some_and(|w| w.iter().any(|w| w == code));
    if has("full") {
        "Saved. MEMORY.md is over its size; dreaming will move detail into notes."
    } else if has("file_too_long") {
        "Saved. This note is over 2,000 tokens."
    } else if has("too_long") {
        "Saved. This line is long for MEMORY.md."
    } else {
        "Saved"
    }
}

/// The first host that takes the memory edits (`editMemoryLine`, `saveMemoryFile`, …): an older one answers
/// `unknown method`, so its keys do nothing there.
pub(in crate::tui) const MEMORY_EDIT_SINCE: &str = "2.58.3";

/// Whether `key` edits memory in the sheet's current place (reading, scrolling and a source message don't).
pub(super) fn edit_key(m: &MemorySheet, key: KeyCode) -> bool {
    use super::memory::Section;
    let KeyCode::Char(c) = key else { return false };
    match &m.mode {
        MemoryMode::File { history: None, .. } => matches!(c, 'e' | 'R' | 'x' | 'h'),
        MemoryMode::Browse => match m.section.layer() {
            Some(_) => matches!(c, 'a' | 'e' | 'E' | 'x' | 'v') || (c == 'I' && m.section == Section::Bot),
            None => m.section == Section::Notes && matches!(c, 'n' | 'N' | 'e' | 'R' | 'x'),
        },
        _ => false,
    }
}

impl App {
    /// Whether the computer's host takes memory edits.
    pub(in crate::tui) fn edits_memory(&self) -> bool {
        crate::compat::at_least(&self.host_version, MEMORY_EDIT_SINCE)
    }

    /// Keys on a fact (About you, This bot): `a` add a line, `e` edit it, `x` forget it, `o` its source message,
    /// `v` move it into a note, `E` edit the layer's whole `MEMORY.md`.
    pub(super) fn fact_key(&mut self, mut m: MemorySheet, key: KeyCode, fact: Option<&Value>) -> Option<Overlay> {
        let shared = m.section.layer().expect("only the facts' sections come here");
        let line = fact.map(|f| s(f, "text"));
        match (key, line) {
            (KeyCode::Char('a'), _) => return self.edit_over(line_fields(&m.bot, shared, None), m),
            (KeyCode::Char('E'), _) => {
                let body = json!({"botId": m.bot, "file": MAIN, "shared": shared});
                self.sheet("memoryFile", body, Reply::MemoryNote(m.bot.clone()));
            }
            (KeyCode::Char('e'), Some(line)) => {
                return self.edit_over(line_fields(&m.bot, shared, Some(&line)), m);
            }
            (KeyCode::Char('v'), Some(line)) => return self.edit_over(move_fields(&m.bot, shared, &line), m),
            (KeyCode::Char('x'), Some(line)) => {
                self.ask_forget_line(m, shared, line);
                return None;
            }
            (KeyCode::Char('o'), Some(_)) => {
                let source = fact.map(|f| &f["source"]).filter(|s| s.is_object());
                match source {
                    Some(source) => {
                        m.mode = MemoryMode::Source { at: source["at"].as_i64().unwrap_or(0), text: s(source, "text") };
                        m.scroll = Scroll::default();
                    }
                    None => self.flash("No source message"),
                }
            }
            _ => {}
        }
        Some(Overlay::Memory(m))
    }

    /// An editor over the memory sheet, which stays under it.
    pub(super) fn edit_over(&mut self, f: Fields, m: MemorySheet) -> Option<Overlay> {
        self.overlays.push(Overlay::Memory(m));
        self.overlays.push(Overlay::Fields(Box::new(f)));
        None
    }

    /// `e` edit, `R` rename, `x` delete a note, from the list or the open note. Editing fetches it first.
    pub(super) fn note_action(&mut self, m: MemorySheet, key: KeyCode, note: NoteRef) -> Option<Overlay> {
        match key {
            KeyCode::Char('e') => {
                let body = json!({"botId": m.bot, "file": note.name, "shared": note.shared});
                self.sheet("memoryFile", body, Reply::MemoryNote(m.bot.clone()));
            }
            KeyCode::Char('R') => return self.edit_over(rename_fields(&m.bot, note), m),
            KeyCode::Char('x') => {
                self.ask_delete_note(m, note);
                return None;
            }
            _ => {}
        }
        Some(Overlay::Memory(m))
    }

    /// Keys on an open note: scroll it and act on it, or (`h`) pick one of its versions to bring back.
    pub(super) fn note_key(&mut self, mut m: MemorySheet, k: KeyEvent) -> Option<Overlay> {
        let MemoryMode::File { detail, history, .. } = &mut m.mode else { return Some(Overlay::Memory(m)) };
        let versions = detail.as_ref().and_then(|d| d["versions"].as_array()).map_or(0, Vec::len);
        if let Some(at) = history {
            match k.code {
                KeyCode::Esc | KeyCode::Char('q' | 'h') => *history = None,
                KeyCode::Down | KeyCode::Char('j') => *at = (*at + 1).min(versions.saturating_sub(1)),
                KeyCode::Up | KeyCode::Char('k') => *at = at.saturating_sub(1),
                KeyCode::Enter => {
                    let d = detail.as_ref().expect("a history shows only once the note is fetched");
                    let version = &d["versions"][*at];
                    // Only a version that holds something else than the note now.
                    if version["content"].is_string() && version["content"] != d["content"] {
                        let body =
                            json!({"botId": m.bot, "shared": d["shared"], "file": d["file"], "version": version["id"]});
                        self.sheet("restoreMemoryFile", body, Reply::MemoryEdited(m.bot.clone()));
                    }
                }
                _ => {}
            }
            return Some(Overlay::Memory(m));
        }
        let note = detail.as_ref().filter(|d| d["content"].is_string()).map(|d| NoteRef::of(d, "file"));
        match (k.code, note) {
            (KeyCode::Esc | KeyCode::Char('q'), _) => m.mode = MemoryMode::Browse,
            (KeyCode::Char('h'), Some(_)) if versions > 0 => *history = Some(0),
            (KeyCode::Char('e' | 'R' | 'x'), Some(note)) => return self.note_action(m, k.code, note),
            _ => {
                m.scroll.key(k);
            }
        }
        Some(Overlay::Memory(m))
    }

    /// Sends what a memory editor holds.
    pub(super) fn save_memory_edit(&self, edit: &MemoryEdit, f: &Fields) {
        let text = |name: &str| f.inputs.iter().find(|i| i.name == name).map_or("", |i| i.ed.text.as_str());
        let mut body = json!({"botId": edit.bot, "shared": edit.shared});
        let method = match &edit.op {
            EditOp::Line(old) => {
                body["old"] = json!(old);
                body["new"] = text("line").trim().into();
                "editMemoryLine"
            }
            EditOp::Move(old) => {
                body["old"] = old.as_str().into();
                body["to"] = note_name(text("to")).into();
                "editMemoryLine"
            }
            EditOp::NewNote | EditOp::Note { .. } => {
                let (file, base) = match &edit.op {
                    EditOp::Note { file, base } => (file.clone(), json!(base)),
                    _ => (note_name(text("file")), Value::Null),
                };
                body["file"] = file.into();
                body["base"] = base;
                body["description"] = text("description").trim().into();
                // A note keeps its text as typed.
                body["body"] = text("body").into();
                "saveMemoryFile"
            }
            EditOp::Main { base } => {
                body["file"] = MAIN.into();
                body["base"] = json!(base);
                body["content"] = text("body").into();
                "saveMemoryFile"
            }
            EditOp::Rename { file, base } => {
                body["file"] = file.as_str().into();
                body["to"] = note_name(text("to")).into();
                body["base"] = json!(base);
                "renameMemoryFile"
            }
        };
        self.sheet(method, body, Reply::MemoryEdited(edit.bot.clone()));
    }

    /// Asks before forgetting a fact's line.
    pub(super) fn ask_forget_line(&mut self, m: MemorySheet, shared: bool, line: String) {
        let c = Confirm {
            title: tr("Forget this?").into_owned(),
            detail: "No bot or dreaming will write it back.".into(),
            note: line.clone(),
            button: "Forget",
            act: ConfirmAct::ForgetMemoryLine { bot: m.bot.clone(), shared, line },
        };
        self.overlays.push(Overlay::Memory(m));
        self.overlays.push(Overlay::Confirm(c));
    }

    /// Asks before deleting a note.
    pub(super) fn ask_delete_note(&mut self, m: MemorySheet, note: NoteRef) {
        let c = Confirm {
            title: tr("Delete {name}?").replace("{name}", &note.name),
            detail: "No bot or dreaming will write it back.".into(),
            note: String::new(),
            button: "Delete",
            act: ConfirmAct::DeleteMemoryFile {
                bot: m.bot.clone(),
                shared: note.shared,
                file: note.name,
                base: note.hash,
            },
        };
        self.overlays.push(Overlay::Memory(m));
        self.overlays.push(Overlay::Confirm(c));
    }

    /// The confirmed forget or delete.
    pub(in crate::tui) fn memory_confirmed(&mut self, act: &ConfirmAct) {
        let (bot, method, body) = match act {
            ConfirmAct::ForgetMemoryLine { bot, shared, line } => {
                (bot, "editMemoryLine", json!({"botId": bot, "shared": shared, "old": line}))
            }
            ConfirmAct::DeleteMemoryFile { bot, shared, file, base } => {
                (bot, "deleteMemoryFile", json!({"botId": bot, "shared": shared, "file": file, "base": base}))
            }
            _ => return,
        };
        self.sheet(method, body, Reply::MemoryEdited(bot.clone()));
    }

    /// A note fetched for its editor: the editor opens over the memory sheet, if that is still where the user is.
    pub(in crate::tui) fn memory_note_fetched(&mut self, bot: &str, v: &Value) {
        let open = matches!(self.overlays.last(), Some(Overlay::Memory(m)) if m.bot == bot);
        if open && v["content"].is_string() {
            let f =
                if v["file"] == MAIN { main_fields(bot, v) } else { note_fields(bot, v["shared"] == true, Some(v)) };
            self.overlays.push(Overlay::Fields(Box::new(f)));
        }
    }

    /// An edit's answer: saved (its warning said), or a conflict, which keeps the editor and what was typed in it,
    /// now over the file as it is.
    pub(in crate::tui) fn memory_edited(&mut self, bot: &str, v: &Value) {
        let editor = match self.overlays.last_mut() {
            Some(Overlay::Fields(f)) if matches!(f.submit, Submit::Memory(_)) => Some(f),
            _ => None,
        };
        if let Some(conflict) = v.get("conflict").filter(|c| c.is_object()) {
            match editor {
                Some(f) => {
                    f.saving = false;
                    f.error = Some(tr("Changed meanwhile").into_owned());
                    if let Submit::Memory(MemoryEdit {
                        op: EditOp::Main { base } | EditOp::Note { base, .. } | EditOp::Rename { base, .. },
                        ..
                    }) = &mut f.submit
                    {
                        *base = conflict["hash"].as_str().map(str::to_owned);
                    }
                }
                None => self.flash("Changed meanwhile"),
            }
            self.refresh_sheets();
            return;
        }
        if editor.is_some() {
            self.overlays.pop();
        }
        // An open note that was renamed or deleted follows it.
        for o in &mut self.overlays {
            if let Overlay::Memory(m) = o
                && m.bot == bot
                && let MemoryMode::File { name, .. } = &mut m.mode
            {
                match v["file"].as_str() {
                    _ if v["hash"].is_null() => m.mode = MemoryMode::Browse,
                    Some(file) if file != MAIN => file.clone_into(name),
                    _ => {}
                }
            }
        }
        self.flash(saved_note(&v["warnings"]));
        self.refresh_sheets();
    }

    /// A memory edit, fetch or import failed: the open editor, or else the sheet, says why.
    pub(in crate::tui) fn memory_edit_failed(&mut self, e: String) {
        if let Some(Overlay::Fields(f)) = self.overlays.last_mut() {
            f.saving = false;
            f.error = Some(e);
            return;
        }
        for o in &mut self.overlays {
            if let Overlay::Memory(m) = o {
                m.busy = false;
                m.error = Some(e.clone());
                if let MemoryMode::Import(i) = &mut m.mode {
                    i.busy = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::test_app;
    use crate::tui::manage::{Scroll, Section};
    use crossterm::event::{KeyCode, KeyEvent};

    fn sheet(section: Section) -> MemorySheet {
        let entries = json!({"entries": [{"id": "1", "text": "Likes tea", "author": "user"}]});
        let files = json!({"bot": {"files": [{"name": "people.md", "hash": "h1"}]}});
        MemorySheet {
            bot: "b".into(),
            view: Some(json!({"yours": entries, "bot": entries, "files": files, "shared": true})),
            section,
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        }
    }

    fn editor(app: &App) -> &Fields {
        let Some(Overlay::Fields(f)) = app.overlays.last() else { panic!("an editor is open") };
        f
    }

    #[tokio::test]
    async fn e_edits_the_line_and_a_conflict_keeps_what_was_typed() {
        let mut app = test_app();
        app.overlays.push(Overlay::Memory(sheet(Section::Yours)));
        app.on_key(KeyEvent::from(KeyCode::Char('e')));
        let f = editor(&app);
        assert_eq!(f.inputs[0].ed.text, "Likes tea");
        assert!(
            matches!(&f.submit, Submit::Memory(MemoryEdit { shared: true, op: EditOp::Line(Some(old)), .. }) if old == "Likes tea")
        );
        app.on_key(KeyEvent::from(KeyCode::Char('s')));
        app.on_sheet_reply(Reply::MemoryEdited("b".into()), Ok(json!({"conflict": {"file": MAIN, "hash": "h2"}})));
        let f = editor(&app);
        assert_eq!((f.inputs[0].ed.text.as_str(), f.error.as_deref()), ("Likes teas", Some("Changed meanwhile")));
        app.on_sheet_reply(
            Reply::MemoryEdited("b".into()),
            Ok(json!({"saved": true, "file": MAIN, "warnings": ["too_long"]})),
        );
        assert!(matches!(app.overlays.last(), Some(Overlay::Memory(_))), "saved: the editor closes");
        assert_eq!(app.hint.as_ref().map(|(t, _)| t.as_str()), Some("Saved. This line is long for MEMORY.md."));
    }

    #[tokio::test]
    async fn a_note_conflict_saves_again_over_the_new_hash() {
        let mut app = test_app();
        app.overlays.push(Overlay::Memory(sheet(Section::Notes)));
        let detail = json!({"file": "people.md", "shared": false, "hash": "h1", "content": "x", "description": "d", "body": "b"});
        app.on_sheet_reply(Reply::MemoryNote("b".into()), Ok(detail));
        assert_eq!(editor(&app).inputs[1].ed.text, "b");
        app.on_sheet_reply(
            Reply::MemoryEdited("b".into()),
            Ok(json!({"conflict": {"file": "people.md", "hash": "h2"}})),
        );
        assert!(
            matches!(&editor(&app).submit, Submit::Memory(MemoryEdit { op: EditOp::Note { base: Some(b), .. }, .. }) if b == "h2")
        );
    }

    #[tokio::test]
    async fn the_whole_memory_md_opens_in_an_editor_over_its_hash() {
        let mut app = test_app();
        app.overlays.push(Overlay::Memory(sheet(Section::Bot)));
        let detail = json!({"file": MAIN, "shared": false, "hash": "h1", "content": "- Likes tea\n"});
        app.on_sheet_reply(Reply::MemoryNote("b".into()), Ok(detail));
        let f = editor(&app);
        assert_eq!(f.inputs[0].ed.text, "- Likes tea\n");
        assert!(
            matches!(&f.submit, Submit::Memory(MemoryEdit { op: EditOp::Main { base: Some(b) }, .. }) if b == "h1")
        );
    }

    #[tokio::test]
    async fn x_asks_before_forgetting_and_deleting() {
        let mut app = test_app();
        app.overlays.push(Overlay::Memory(sheet(Section::Bot)));
        app.on_key(KeyEvent::from(KeyCode::Char('x')));
        assert!(matches!(
            app.overlays.last(),
            Some(Overlay::Confirm(Confirm { act: ConfirmAct::ForgetMemoryLine { shared: false, .. }, .. }))
        ));
        app.overlays.clear();
        app.overlays.push(Overlay::Memory(sheet(Section::Notes)));
        app.on_key(KeyEvent::from(KeyCode::Char('x')));
        assert!(
            matches!(app.overlays.last(), Some(Overlay::Confirm(Confirm { act: ConfirmAct::DeleteMemoryFile { base: Some(b), .. }, .. })) if b == "h1")
        );
    }

    #[tokio::test]
    async fn an_older_host_takes_no_edit_keys() {
        let mut app = test_app();
        app.host_version = "2.58.2".into();
        for (section, key) in [(Section::Bot, 'x'), (Section::Bot, 'a'), (Section::Notes, 'n')] {
            app.overlays.clear();
            app.overlays.push(Overlay::Memory(sheet(section)));
            app.on_key(KeyEvent::from(KeyCode::Char(key)));
            assert!(matches!(app.overlays.last(), Some(Overlay::Memory(_))), "{key} edits nothing on 2.58.2");
        }
    }

    #[test]
    fn note_names_get_md_and_warnings_their_note() {
        assert_eq!(note_name(" health/allergies "), "health/allergies.md");
        assert_eq!(note_name("people.md"), "people.md");
        assert_eq!(saved_note(&json!(["file_too_long"])), "Saved. This note is over 2,000 tokens.");
        assert_eq!(saved_note(&json!([])), "Saved");
    }
}
