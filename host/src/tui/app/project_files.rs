//! The project's agent files on a sheet of their own, opened with Enter on the bot form's Project agent settings
//! (`docs/features/project-agent-settings.md`, Clients): the groups, foldable, and a filter.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::HashMap;

use super::project_groups::{Group, GroupKey};
use super::project_settings::ProjectSettings;
use super::{App, Editor, Overlay};

/// The sheet's state; its files are the bot's, read again on every draw and key.
pub struct ProjectFilesSheet {
    pub bot_id: String,
    pub filter: Editor,
    /// The row under the cursor ([`ProjectFilesSheet::rows`]).
    pub cursor: usize,
    /// The user's own folds, by group: `true` open. A group without one is open when it has a problem.
    pub folds: HashMap<GroupKey, bool>,
}

/// A line the cursor stops on: a group's heading, or a file of an open group (by their indexes in the groups).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Heading(usize),
    File(usize, usize),
}

impl ProjectFilesSheet {
    pub fn new(bot_id: &str) -> Self {
        Self { bot_id: bot_id.to_owned(), filter: Editor::default(), cursor: 0, folds: HashMap::new() }
    }

    /// Whether `group` shows its files: every group with a match while filtering, else the user's fold, else open when
    /// it has a problem.
    pub fn open(&self, group: &Group<'_>) -> bool {
        !self.filter.text.trim().is_empty()
            || self.folds.get(&group.key()).copied().unwrap_or_else(|| group.has_problem())
    }

    /// The headings, each followed by its files when it is open.
    pub fn rows(&self, groups: &[Group<'_>]) -> Vec<Row> {
        let mut rows = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            rows.push(Row::Heading(g));
            if self.open(group) {
                rows.extend((0..group.files.len()).map(|f| Row::File(g, f)));
            }
        }
        rows
    }

    /// The cursor, kept on a row.
    pub fn row(&self, rows: &[Row]) -> usize {
        self.cursor.min(rows.len().saturating_sub(1))
    }

    /// A key on the sheet; `false` closes it.
    fn key(&mut self, settings: &ProjectSettings, k: KeyEvent) -> bool {
        let groups = settings.groups(&self.filter.text);
        let rows = self.rows(&groups);
        let at = self.row(&rows);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc if self.filter.text.is_empty() => return false,
            KeyCode::Esc => self.set_filter(Editor::default()),
            KeyCode::Down => self.cursor = (at + 1).min(rows.len().saturating_sub(1)),
            KeyCode::Up => self.cursor = at.saturating_sub(1),
            KeyCode::Enter | KeyCode::Right => {
                if let Some(Row::Heading(g)) = rows.get(at) {
                    self.folds.insert(groups[*g].key(), true);
                }
            }
            KeyCode::Left => match rows.get(at) {
                Some(Row::Heading(g)) => {
                    self.folds.insert(groups[*g].key(), false);
                }
                Some(Row::File(g, _)) => {
                    self.folds.insert(groups[*g].key(), false);
                    self.cursor = rows.iter().position(|r| *r == Row::Heading(*g)).unwrap_or(0);
                }
                None => {}
            },
            KeyCode::Char(_) | KeyCode::Backspace if !ctrl => {
                let mut filter = std::mem::take(&mut self.filter);
                filter.key(k);
                self.set_filter(filter);
            }
            _ => {}
        }
        true
    }

    /// A paste types into the filter.
    pub fn paste(&mut self, s: &str) {
        let mut filter = std::mem::take(&mut self.filter);
        filter.insert(s);
        self.set_filter(filter);
    }

    /// A new filter starts at the top.
    fn set_filter(&mut self, filter: Editor) {
        self.filter = filter;
        self.cursor = 0;
    }
}

impl App {
    /// Enter on the form's Project agent settings: its files.
    pub(in crate::tui) fn open_project_files(&mut self, bot_id: &str) {
        self.overlays.push(Overlay::ProjectFiles(ProjectFilesSheet::new(bot_id)));
    }

    pub(super) fn project_files_key(&self, mut sheet: ProjectFilesSheet, k: KeyEvent) -> Option<Overlay> {
        // Its settings gone (no default project any more): nothing to show.
        let settings = self.bots.get(&sheet.bot_id)?.project_settings.as_ref()?;
        sheet.key(settings, k).then_some(Overlay::ProjectFiles(sheet))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bot, test_app};
    use super::*;
    use serde_json::json;

    /// An app with bot `b`: Claude's instructions and three skills, one kept, and Codex's config.
    fn app() -> App {
        let mut app = test_app();
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "projects": ["/code/app"],
            "projectSettings": {"project": "/code/app", "state": "on", "files": [
                {"path": "CLAUDE.md", "name": "CLAUDE.md", "agent": "claude", "category": "instructions", "status": "linked"},
                {"path": ".claude/skills/animate", "name": "animate", "agent": "claude", "category": "skills", "status": "linked"},
                {"path": ".claude/skills/deploy", "name": "deploy", "agent": "claude", "category": "skills", "status": "kept"},
                {"path": ".claude/skills/review", "name": "review", "agent": "claude", "category": "skills", "status": "linked"},
                {"path": ".codex/config.toml", "name": "config.toml", "agent": "codex", "category": "settings", "status": "linked"}]}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.open_project_files("b");
        app
    }

    fn press(app: &mut App, code: KeyCode) {
        let Some(Overlay::ProjectFiles(sheet)) = app.overlays.pop() else { panic!("the sheet is on top") };
        if let Some(o) = app.project_files_key(sheet, KeyEvent::from(code)) {
            app.overlays.push(o);
        }
    }

    fn rows(app: &App) -> (Vec<Row>, usize) {
        let Some(Overlay::ProjectFiles(sheet)) = app.overlays.last() else { panic!("the sheet is on top") };
        let settings = app.bots["b"].project_settings.as_ref().expect("settings");
        let rows = sheet.rows(&settings.groups(&sheet.filter.text));
        let at = sheet.row(&rows);
        (rows, at)
    }

    #[test]
    fn a_group_with_a_problem_starts_open_and_the_arrows_fold_and_unfold() {
        let mut app = app();
        // Instructions, Skills (open: a kept skill, its three files), Codex's Settings.
        let (r, _) = rows(&app);
        assert_eq!(
            r,
            [Row::Heading(0), Row::Heading(1), Row::File(1, 0), Row::File(1, 1), Row::File(1, 2), Row::Heading(2)]
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(rows(&app).0.len(), 7, "Enter opens Instructions");
        press(&mut app, KeyCode::Left);
        assert_eq!(rows(&app).0.len(), 6, "← closes it again");
        for _ in 0..3 {
            press(&mut app, KeyCode::Down);
        }
        assert_eq!(rows(&app).1, 3);
        press(&mut app, KeyCode::Left);
        assert_eq!(rows(&app), (vec![Row::Heading(0), Row::Heading(1), Row::Heading(2)], 1), "a file's ← goes home");
        press(&mut app, KeyCode::Right);
        assert_eq!(rows(&app).0.len(), 6, "→ opens it");
        for _ in 0..9 {
            press(&mut app, KeyCode::Down);
        }
        assert_eq!(rows(&app).1, 5, "the cursor stops at the last row");
    }

    #[test]
    fn a_paste_lands_in_the_filter_not_the_chat() {
        let mut app = app();
        app.selected = Some("b".into());
        app.on_paste("anim");
        assert!(matches!(app.overlays.last(), Some(Overlay::ProjectFiles(s)) if s.filter.text == "anim"));
        assert_eq!(rows(&app).0, [Row::Heading(0), Row::File(0, 0)]);
        assert!(app.drafts.get("b").is_none_or(|d| d.text.is_empty()), "the chat's draft stays empty");
    }

    #[test]
    fn typing_filters_with_every_match_open_and_esc_clears_then_closes() {
        let mut app = app();
        for c in "ANI".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert_eq!(rows(&app).0, [Row::Heading(0), Row::File(0, 0)], "only Skills, open, with animate");
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Char('z'));
        assert!(rows(&app).0.is_empty(), "nothing matches Az");
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.overlays.last(), Some(Overlay::ProjectFiles(s)) if s.filter.text == "Azq"), "q types");
        press(&mut app, KeyCode::Esc);
        assert_eq!(rows(&app).0.len(), 6, "Esc clears the filter");
        press(&mut app, KeyCode::Esc);
        assert!(app.overlays.is_empty(), "then closes");
    }
}
