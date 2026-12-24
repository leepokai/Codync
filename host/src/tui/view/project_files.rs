//! The project's agent files on their own sheet: a filter, then each agent and its groups, foldable (a folded agent
//! sums up its files' statuses), each open group with its files (full path and status) and what they need or carry.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use super::super::app::{App, ProjectFilesRow as Row, ProjectFilesSheet, agent_summary};
use super::super::l10n::tr;
use super::super::md::{truncate_path, width as w};
use super::buffer::{centered, frame_box, hline, put, restyle, text_lines, u, window};
use super::foot::ruled_foot;
use super::overlay::field_line;
use super::project_settings::{file_notes, status_label};
use super::style::theme;

pub(super) fn project_files(buf: &mut Buffer, area: Rect, app: &App, sheet: &ProjectFilesSheet) {
    let t = theme();
    let r = centered(area, 84, area.height.saturating_sub(4));
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Project agent settings").as_ref(), t.text)));
    field_line(buf, Rect::new(inner.x, inner.y, inner.width, 1), inner.y, &sheet.filter, "Filter files", true);
    hline(buf, inner.x, inner.y + 1, inner.width, t.dim.patch(t.panel));
    let list = Rect { y: inner.y + 2, height: inner.height.saturating_sub(2), ..inner };
    let body = ruled_foot(buf, list, None, "Enter or → opens an agent or a group, ← closes it, type to filter");
    let lines = sheet_lines(app, sheet, usize::from(body.width));
    if lines.is_empty() {
        put(buf, body.x, body.y, body.width, tr("No files match").as_ref(), t.dim.patch(t.panel));
        return;
    }
    // Down to the last line of the picked row.
    let cursor = lines.iter().rposition(|line| line.selected).unwrap_or(0);
    let h = usize::from(body.height);
    for (y, line) in (body.y..).zip(lines.iter().skip(window(cursor, h)).take(h)) {
        let base = if line.selected { t.sel } else { t.panel };
        if line.selected {
            restyle(buf, Rect::new(body.x - 1, y, body.width + 2, 1), t.sel);
        }
        put(buf, body.x, y, body.width, &line.text, line.style.patch(base));
    }
}

/// A line of the sheet: a group's heading, a file, or a file's note.
struct Line {
    /// On the cursor.
    selected: bool,
    text: String,
    style: Style,
}

/// A row's lines in `width` cells: `name` after `indent` cells with `says` beside it, or on lines of its own under it.
/// A name longer than its line shows whole on the picked row, else loses its middle.
fn row_lines(selected: bool, indent: usize, name: &str, says: &str, style: Style, width: usize) -> Vec<Line> {
    let (pad, line) = (" ".repeat(indent), |text| Line { selected, text, style });
    if says.is_empty() || indent + w(name) + 2 + w(says) <= width {
        return vec![line(format!("{pad}{name}  {says}").trim_end().to_owned())];
    }
    let name = if selected {
        said_under(indent, name, width)
    } else {
        vec![format!("{pad}{}", truncate_path(name, width.saturating_sub(indent)))]
    };
    name.into_iter().chain(said_under(indent + 2, says, width)).map(line).collect()
}

/// `says` whole over lines of `width` cells, after `indent` of them.
fn said_under(indent: usize, says: &str, width: usize) -> Vec<String> {
    let lines = text_lines(says, u(width.saturating_sub(indent)), usize::MAX);
    lines.into_iter().map(|line| format!("{}{line}", " ".repeat(indent))).collect()
}

/// The sheet's lines in `width` cells, each heading and file followed by the file's notes.
fn sheet_lines(app: &App, sheet: &ProjectFilesSheet, width: usize) -> Vec<Line> {
    let t = theme();
    let Some(settings) = app.bots.get(&sheet.bot_id).and_then(|b| b.project_settings.as_ref()) else {
        return Vec::new();
    };
    let groups = settings.groups(&sheet.filter.text);
    let rows = sheet.rows(&groups);
    let at = sheet.row(&rows);
    let mut lines = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let selected = i == at;
        match *row {
            Row::Agent(g) => {
                let agent = groups[g].agent;
                let name = app.agent_name(agent);
                let (name, summary, style) = if sheet.agent_open(agent) {
                    (format!("▾ {name}"), String::new(), t.bold)
                } else {
                    let (problem, summary) = agent_summary(&groups, agent);
                    (format!("▸ {name}"), summary, if problem { t.amber } else { t.bold })
                };
                lines.extend(row_lines(selected, 0, &name, &summary, style, width));
            }
            Row::Heading(g) => {
                let group = &groups[g];
                let chevron = if sheet.open(group) { "▾" } else { "▸" };
                let style = if group.has_problem() { t.amber } else { t.bold };
                let title = tr(group.category.label());
                let title = format!("{chevron} {title} ({})", group.files.len());
                lines.extend(row_lines(selected, 2, &title, &group.summary(), style, width));
            }
            Row::File(g, f) => {
                let file = groups[g].files[f];
                let style = if file.problem() { t.amber } else { t.text };
                lines.extend(row_lines(selected, 6, &file.path, &status_label(file), style, width));
                let notes = file_notes(file).into_iter();
                lines.extend(notes.flat_map(|(note, style)| {
                    let under = said_under(8, &note, width);
                    under.into_iter().map(move |text| Line { selected: false, text, style })
                }));
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{Bot, test_app};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::json;

    fn drawn(app: &mut App, height: u16) -> String {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, height)).expect("terminal");
        terminal.draw(|frame| super::super::draw(frame, app)).expect("draw the sheet");
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_sheet_draws_open_groups_with_full_paths_and_says_when_nothing_matches() {
        let mut app = test_app();
        let mut files = vec![
            json!({"path": ".codex/config.toml", "name": "config.toml", "agent": "codex", "category": "settings",
                   "status": "untrusted"}),
            json!({"path": ".mcp.json", "name": ".mcp.json", "agent": "claude", "category": "mcp", "status": "linked",
                   "servers": [{"name": "db", "as": "db"}]}),
        ];
        files.extend((0..30).map(|n| {
            json!({"path": format!(".claude/skills/skill-{n:02}"), "name": format!("skill-{n:02}"),
                   "agent": "claude", "category": "skills", "status": "linked"})
        }));
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "projects": ["/code/app"],
            "projectSettings": {"project": "/code/app", "state": "on", "files": files}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app.open_project_files("b");
        let text = drawn(&mut app, 30);
        let agent = app.agent_name("codex");
        let claude = app.agent_name("claude");
        for shown in [
            "Project agent settings".to_owned(),
            format!("▾ {agent}"),
            "  ▾ Settings (1)  1 not trusted".to_owned(),
            "      .codex/config.toml  Codex doesn't trust this project yet".to_owned(),
            "        Open the project once with Codex and trust it".to_owned(),
            format!("▾ {claude}"),
            "  ▸ MCP servers (1)  1 linked".to_owned(),
            "  ▸ Skills (30)  30 linked".to_owned(),
            "Enter or → opens an agent or a group, ← closes it, type to filter".to_owned(),
        ] {
            assert!(text.contains(&shown), "{shown}: {text}");
        }
        assert!(text.find("Settings (1)") < text.find("MCP servers"), "Codex first, as the host lists it: {text}");
        assert!(!text.contains("skill-00"), "folded: {text}");

        let press = |app: &mut App, code: KeyCode, times: usize| {
            for _ in 0..times {
                app.on_key(KeyEvent::from(code));
            }
        };
        // Claude's heading (after Codex's 3 rows), folded: its files summed up; opened again, its Skills.
        press(&mut app, KeyCode::Down, 3);
        press(&mut app, KeyCode::Left, 1);
        let text = drawn(&mut app, 30);
        assert!(text.contains(&format!("▸ {claude}  31 linked")) && !text.contains("MCP servers"), "folded: {text}");
        press(&mut app, KeyCode::Enter, 1);
        press(&mut app, KeyCode::Down, 2);
        press(&mut app, KeyCode::Enter, 1);
        let text = drawn(&mut app, 30);
        assert!(text.contains("      .claude/skills/skill-00  Linked"), "full paths: {text}");
        press(&mut app, KeyCode::Down, 40);
        assert!(drawn(&mut app, 30).contains("skill-29"), "the list scrolls to the cursor");
        for c in "nothing".chars() {
            press(&mut app, KeyCode::Char(c), 1);
        }
        assert!(drawn(&mut app, 30).contains("No files match"));
    }
}
