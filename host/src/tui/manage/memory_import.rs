//! Import from Claude Code: the notes it keeps for the bot's folders, grouped by type, each picked unless it came in
//! before or, while the bot doesn't remember things about the user, it is about the user.

use super::super::app::{App, Overlay};
use super::super::l10n::tr;
use super::{MemoryMode, MemorySheet, Reply, s};
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

/// Claude Code's note types in the order the sheet groups them, with their headings.
pub const IMPORT_TYPES: [(&str, &str); 4] =
    [("feedback", "Feedback"), ("project", "Project"), ("reference", "Reference"), ("user", "About you")];

#[derive(Default)]
pub struct Import {
    /// The notes, grouped by type; `None` until the host answers.
    pub notes: Option<Vec<ImportNote>>,
    pub cursor: usize,
    pub busy: bool,
}

pub struct ImportNote {
    pub folder: String,
    pub file: String,
    pub kind: String,
    pub description: String,
    pub tokens: u64,
    /// The note's name in Codync.
    pub to: String,
    pub imported: bool,
    pub picked: bool,
}

impl Import {
    /// `memoryImportSources`'s notes, grouped by type; `remembers`: the bot remembers things about the user.
    pub fn load(&mut self, v: &Value, remembers: bool) {
        let mut notes: Vec<ImportNote> = v["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|source| {
                source["notes"].as_array().into_iter().flatten().map(|n| {
                    let imported = n["imported"] == true;
                    let kind = s(n, "type");
                    ImportNote {
                        folder: s(source, "folder"),
                        file: s(n, "file"),
                        picked: !imported && (remembers || kind != "user"),
                        kind,
                        description: s(n, "description"),
                        tokens: n["tokens"].as_u64().unwrap_or(0),
                        to: s(n, "as"),
                        imported,
                    }
                })
            })
            .collect();
        notes.sort_by_key(|n| IMPORT_TYPES.iter().position(|(k, _)| *k == n.kind).unwrap_or(IMPORT_TYPES.len()));
        self.cursor = 0;
        self.notes = Some(notes);
    }

    /// The picked notes, as `importMemory` takes them.
    fn picked(&self) -> Vec<Value> {
        let notes = self.notes.iter().flatten().filter(|n| n.picked);
        notes.map(|n| json!({"folder": n.folder, "file": n.file})).collect()
    }
}

impl App {
    /// `I`: Claude Code's notes, to pick from.
    pub(super) fn open_import(&mut self, m: &mut MemorySheet) {
        m.mode = MemoryMode::Import(Import::default());
        self.sheet("memoryImportSources", m.body(), Reply::MemoryImportSources(m.bot.clone()));
    }

    pub(super) fn import_key(&mut self, mut m: MemorySheet, k: KeyEvent) -> Overlay {
        let MemoryMode::Import(i) = &mut m.mode else { return Overlay::Memory(m) };
        let count = i.notes.as_ref().map_or(0, Vec::len);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => m.mode = MemoryMode::Browse,
            KeyCode::Down | KeyCode::Char('j') => i.cursor = (i.cursor + 1).min(count.saturating_sub(1)),
            KeyCode::Up | KeyCode::Char('k') => i.cursor = i.cursor.saturating_sub(1),
            KeyCode::Char(' ') => {
                if let Some(n) = i.notes.as_mut().and_then(|n| n.get_mut(i.cursor)) {
                    n.picked = !n.picked;
                }
            }
            KeyCode::Enter if !i.busy => {
                let files = i.picked();
                if !files.is_empty() {
                    i.busy = true;
                    self.sheet(
                        "importMemory",
                        json!({"botId": m.bot, "files": files}),
                        Reply::MemoryImported(m.bot.clone()),
                    );
                }
            }
            _ => {}
        }
        Overlay::Memory(m)
    }

    pub(in crate::tui) fn import_sources(&mut self, bot: &str, v: &Value) {
        let remembers = self.bots.get(bot).is_none_or(|b| b.remembering_person);
        for o in &mut self.overlays {
            if let Overlay::Memory(m) = o
                && m.bot == bot
                && let MemoryMode::Import(i) = &mut m.mode
            {
                i.load(v, remembers);
            }
        }
    }

    /// Imported: back to the bot's memory, saying how many came in.
    pub(in crate::tui) fn memory_imported(&mut self, bot: &str, v: &Value) {
        for o in &mut self.overlays {
            if let Overlay::Memory(m) = o
                && m.bot == bot
                && matches!(m.mode, MemoryMode::Import(_))
            {
                m.mode = MemoryMode::Browse;
            }
        }
        let count = |k: &str| v[k].as_array().map_or(0, Vec::len).to_string();
        let note = tr("Imported {count}, skipped {skipped}");
        self.flash(&note.replace("{count}", &count("imported")).replace("{skipped}", &count("skipped")));
        self.refresh_sheets();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_group_by_type_and_pick_what_is_new() {
        let note = |file: &str, kind: &str, imported: bool| json!({"file": file, "type": kind, "imported": imported});
        let v = json!({"sources": [{"folder": "/w", "notes": [
            note("a.md", "user", false), note("b.md", "project", true), note("c.md", "feedback", false),
        ]}]});
        let mut i = Import::default();
        i.load(&v, false);
        let notes = i.notes.as_ref().expect("loaded");
        let shown: Vec<_> = notes.iter().map(|n| (n.file.as_str(), n.picked)).collect();
        assert_eq!(
            shown,
            [("c.md", true), ("b.md", false), ("a.md", false)],
            "about the user: off while not remembered"
        );
        i.load(&v, true);
        assert_eq!(i.picked(), [json!({"folder": "/w", "file": "c.md"}), json!({"folder": "/w", "file": "a.md"})]);
    }
}
