//! The project's agent files on a sheet of their own, opened with Enter on the bot form's Project agent settings
//! (`docs/features/project-agent-settings.md`, Clients): each agent and its groups, foldable, and a filter.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::{HashMap, HashSet};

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
    /// The agents the user folded (all their groups): open by default. Kept on [`App::folded_project_agents`].
    pub folded_agents: HashSet<String>,
}

/// A line the cursor stops on: an agent's heading (by its first group's index), a group's heading, or a file of an
/// open group (by their indexes in the groups).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Agent(usize),
    Heading(usize),
    File(usize, usize),
}

impl ProjectFilesSheet {
    pub fn new(bot_id: &str, folded_agents: HashSet<String>) -> Self {
        Self { bot_id: bot_id.to_owned(), filter: Editor::default(), cursor: 0, folds: HashMap::new(), folded_agents }
    }

    fn filtering(&self) -> bool {
        !self.filter.text.trim().is_empty()
    }

    /// Whether `group` shows its files: every group with a match while filtering, else the user's fold, else open when
    /// it has a problem.
    pub fn open(&self, group: &Group<'_>) -> bool {
        self.filtering() || self.folds.get(&group.key()).copied().unwrap_or_else(|| group.has_problem())
    }

    /// Whether `agent` shows its groups: always while filtering, else unless the user folded it.
    pub fn agent_open(&self, agent: &str) -> bool {
        self.filtering() || !self.folded_agents.contains(agent)
    }

    /// Each agent's heading, followed while it is open by its groups' headings, each followed by its files when open.
    pub fn rows(&self, groups: &[Group<'_>]) -> Vec<Row> {
        let mut rows = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            if g == 0 || groups[g - 1].agent != group.agent {
                rows.push(Row::Agent(g));
            }
            if !self.agent_open(group.agent) {
                continue;
            }
            rows.push(Row::Heading(g));
            if self.open(group) {
                rows.extend((0..group.files.len()).map(|f| Row::File(g, f)));
            }
        }
        rows
    }

    /// Folds or opens what the row at `at` belongs to (`open`): an agent's heading its agent, a group's heading its
    /// group, a file its group (the cursor going to that heading). A fold while filtering changes nothing.
    fn fold(&mut self, groups: &[Group<'_>], rows: &[Row], at: usize, open: bool) {
        if self.filtering() {
            return;
        }
        match rows.get(at) {
            Some(Row::Agent(g)) if open => {
                self.folded_agents.remove(groups[*g].agent);
            }
            Some(Row::Agent(g)) => {
                self.folded_agents.insert(groups[*g].agent.to_owned());
            }
            Some(Row::Heading(g)) => {
                self.folds.insert(groups[*g].key(), open);
            }
            Some(Row::File(g, _)) if !open => {
                self.folds.insert(groups[*g].key(), false);
                self.cursor = rows.iter().position(|r| *r == Row::Heading(*g)).unwrap_or(0);
            }
            Some(Row::File(..)) | None => {}
        }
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
            KeyCode::Enter | KeyCode::Right => self.fold(&groups, &rows, at, true),
            KeyCode::Left => self.fold(&groups, &rows, at, false),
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
        let folded = self.folded_project_agents.clone();
        self.overlays.push(Overlay::ProjectFiles(ProjectFilesSheet::new(bot_id, folded)));
    }

    pub(super) fn project_files_key(&mut self, mut sheet: ProjectFilesSheet, k: KeyEvent) -> Option<Overlay> {
        // Its settings gone (no default project any more): nothing to show.
        let settings = self.bots.get(&sheet.bot_id)?.project_settings.as_ref()?;
        let open = sheet.key(settings, k);
        self.folded_project_agents.clone_from(&sheet.folded_agents);
        open.then_some(Overlay::ProjectFiles(sheet))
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
        // Claude (Instructions, Skills open: a kept skill, its three files), then Codex (Settings).
        let all = [
            Row::Agent(0),
            Row::Heading(0),
            Row::Heading(1),
            Row::File(1, 0),
            Row::File(1, 1),
            Row::File(1, 2),
            Row::Agent(2),
            Row::Heading(2),
        ];
        assert_eq!(rows(&app).0, all);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(rows(&app).0.len(), 9, "Enter opens Instructions");
        press(&mut app, KeyCode::Left);
        assert_eq!(rows(&app).0.len(), 8, "← closes it again");
        for _ in 0..3 {
            press(&mut app, KeyCode::Down);
        }
        assert_eq!(rows(&app).1, 4);
        press(&mut app, KeyCode::Left);
        let folded = vec![Row::Agent(0), Row::Heading(0), Row::Heading(1), Row::Agent(2), Row::Heading(2)];
        assert_eq!(rows(&app), (folded, 2), "a file's ← goes home");
        press(&mut app, KeyCode::Right);
        assert_eq!(rows(&app).0.len(), 8, "→ opens it");
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Up);
        press(&mut app, KeyCode::Left);
        assert_eq!(rows(&app).0, [Row::Agent(0), Row::Agent(2), Row::Heading(2)], "← on an agent folds all its groups");
        press(&mut app, KeyCode::Enter);
        assert_eq!(rows(&app).0, all, "Enter opens it as it was");
        for _ in 0..9 {
            press(&mut app, KeyCode::Down);
        }
        assert_eq!(rows(&app).1, 7, "the cursor stops at the last row");
    }

    #[test]
    fn a_paste_lands_in_the_filter_not_the_chat() {
        let mut app = app();
        app.selected = Some("b".into());
        app.on_paste("anim");
        assert!(matches!(app.overlays.last(), Some(Overlay::ProjectFiles(s)) if s.filter.text == "anim"));
        assert_eq!(rows(&app).0, [Row::Agent(0), Row::Heading(0), Row::File(0, 0)]);
        assert!(app.drafts.get("b").is_none_or(|d| d.text.is_empty()), "the chat's draft stays empty");
    }

    #[test]
    fn typing_filters_with_every_match_open_and_esc_clears_then_closes() {
        let mut app = app();
        press(&mut app, KeyCode::Left);
        assert_eq!(rows(&app).0.len(), 3, "Claude folded");
        for c in "ANI".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        let only = [Row::Agent(0), Row::Heading(0), Row::File(0, 0)];
        assert_eq!(rows(&app).0, only, "only Claude's Skills, open, with animate");
        press(&mut app, KeyCode::Left);
        assert_eq!(rows(&app).0, only, "a fold while filtering changes nothing");
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::Char('z'));
        assert!(rows(&app).0.is_empty(), "nothing matches Az");
        press(&mut app, KeyCode::Char('q'));
        assert!(matches!(app.overlays.last(), Some(Overlay::ProjectFiles(s)) if s.filter.text == "Azq"), "q types");
        press(&mut app, KeyCode::Esc);
        assert_eq!(rows(&app).0.len(), 3, "Esc clears the filter: Claude folded again");
        press(&mut app, KeyCode::Esc);
        assert!(app.overlays.is_empty(), "then closes");
        app.open_project_files("b");
        assert_eq!(rows(&app).0.len(), 3, "reopened, Claude is still folded");
    }
}
