//! Overlays over the dimmed screen, and their text fields.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use super::super::app::{App, Editor, Overlay, tilde};
use super::super::manage::ThreadNavigationBlock;
use super::super::md::{truncate, width as w, wrap};
use super::buffer::{centered, dim_all, frame_box, put, put_line, restyle, rput, u, window};
use super::forms::{form_view, group_view};
use super::goto::goto;
use super::help::help;
use super::new_bot::new_bot_view;
use super::pair::pair;
use super::set_cursor;
use super::style::{rgb, theme};
use super::usage::{usage, usage_chooser};

pub(super) fn overlays(f: &mut Frame<'_>, app: &mut App) {
    if app.overlays.is_empty() {
        return;
    }
    let area = f.area();
    let buf = f.buffer_mut();
    dim_all(buf);
    app.hits.clicks.clear();
    // Only the top overlay is live; draw it alone over the dimmed screen.
    if let Some(top) = app.overlays.pop() {
        let block = ThreadNavigationBlock::in_overlays(&app.overlays);
        overlay(buf, area, app, &top, block);
        app.overlays.push(top);
    }
}

fn overlay(buf: &mut Buffer, area: Rect, app: &mut App, top: &Overlay, block: Option<ThreadNavigationBlock>) {
    match top {
        Overlay::Goto(g) => {
            let items = app.goto_items(g);
            goto(buf, area, app, g, &items, block);
        }
        Overlay::Help(filter) => help(buf, area, filter, app.any_work()),
        Overlay::LeadAgent(scroll) => super::lead_agent::lead_agent(buf, area, *scroll),
        Overlay::Confirm(c) => {
            let t = theme();
            // The title already includes a bot or device name. Translating it
            // here would also translate a name that is itself a phrase.
            let detail = super::super::l10n::tr(&c.detail);
            let note = super::super::l10n::tr(&c.note);
            let button = super::super::l10n::tr(c.button);
            let cancel = super::super::l10n::tr("Cancel");
            // A detail of several lines (what may happen) wraps, and the box grows with it.
            let lines: Vec<_> = detail
                .lines()
                .flat_map(|line| wrap(&[Span::styled(line.to_owned(), t.text.patch(t.panel))], 58, &[], &[]))
                .collect();
            let r = centered(area, 62, u(lines.len().max(1) + 7));
            let inner = frame_box(buf, r, t.red, t.panel, None);
            put(buf, inner.x, inner.y, inner.width, &c.title, t.red.patch(t.panel).add_modifier(Modifier::BOLD));
            for (y, line) in (inner.y + 1..inner.bottom()).zip(&lines) {
                put_line(buf, inner.x, y, inner.width, line);
            }
            let after = inner.y + u(lines.len().max(1));
            put(buf, inner.x, after + 1, inner.width, note.as_ref(), t.secondary.patch(t.panel));
            let danger = if t.color {
                Style::default().fg(t.on_color).bg(rgb(0xF0A7A7)).add_modifier(Modifier::BOLD)
            } else {
                t.sel
            };
            let key = c.act.confirmation_letter().unwrap_or('↵');
            let x = put(buf, inner.x, after + 3, 30, &format!(" {key} {button} "), danger) + 1;
            put(buf, x, after + 3, 14, &format!(" esc {cancel} "), t.text.patch(t.btn).add_modifier(Modifier::BOLD));
        }
        Overlay::ThreadDraftKept => {
            let t = theme();
            let inner = frame_box(buf, centered(area, 62, 8), t.text, t.panel, None);
            let title = super::super::l10n::tr("Draft kept");
            let back = super::super::l10n::tr("Back");
            put(buf, inner.x, inner.y, inner.width, &title, t.bold.patch(t.panel));
            put(buf, inner.x, inner.y + 4, inner.width, &format!(" esc {back} "), t.text.patch(t.btn));
        }
        Overlay::MovedThreadDraft(review) => super::thread::moved_thread_draft(buf, area, app, review),
        Overlay::NewBot(n) => new_bot_view(buf, area, n),
        Overlay::Folder(p) => {
            let t = theme();
            let matches = App::folder_matches(p);
            let r = centered(area, 74, 22);
            let inner = frame_box(buf, r, t.text, t.panel, Some(("Choose workspace", t.text)));
            let shown = tilde(&p.path, &app.home);
            let no_recent = p.mode == crate::tui::app::FolderMode::Recent && !p.busy && p.recent.is_empty();
            let path = match p.mode {
                crate::tui::app::FolderMode::Recent if no_recent => "^B Browse other folders".to_owned(),
                crate::tui::app::FolderMode::Recent => "Recent workspaces".to_owned(),
                crate::tui::app::FolderMode::Path => "Enter folder path".to_owned(),
                crate::tui::app::FolderMode::Browse => shown.clone(),
            };
            let x = put(
                buf,
                inner.x,
                inner.y,
                inner.width / 2,
                &truncate(&path, usize::from(inner.width / 2)),
                t.secondary.patch(t.panel),
            );
            if !no_recent {
                field_line(buf, Rect::new(x, inner.y, inner.right().saturating_sub(x), 1), inner.y, &p.query, "", true);
            }
            let mut y = inner.y + 2;
            if let Some(e) = &p.error {
                put(buf, inner.x, y, inner.width, e, t.red.patch(t.panel));
                y += 1;
            }
            if p.busy {
                put(buf, inner.x, y, inner.width, "Loading…", t.dim.patch(t.panel));
                y += 1;
            }
            // The rows fill what the error and loading lines leave above the footer, never past it.
            let list_h = usize::from(inner.bottom().saturating_sub(3).saturating_sub(y));
            for (i, d) in matches.iter().enumerate().skip(window(p.cursor, list_h)).take(list_h) {
                let sel = i == p.cursor;
                let base = if sel { t.sel } else { t.panel };
                if sel {
                    restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
                }
                put(buf, inner.x, y, 2, "▸", t.secondary.patch(base));
                put(
                    buf,
                    inner.x + 2,
                    y,
                    inner.width - 10,
                    &format!("{}/", d.name),
                    if sel { t.bold } else { t.text }.patch(base),
                );
                if d.git {
                    rput(buf, inner.right(), y, "git", t.dim.patch(base));
                }
                y += 1;
            }
            let chosen = matches.get(p.cursor).map_or(shown.clone(), |d| tilde(&d.path, &app.home));
            put(
                buf,
                inner.x,
                inner.bottom() - 2,
                inner.width,
                &format!("↵ use {}", truncate(&chosen, usize::from(inner.width.saturating_sub(8)))),
                t.text.patch(t.panel),
            );
            put(
                buf,
                inner.x,
                inner.bottom() - 1,
                inner.width,
                "→ open  ← up  . use current  ^R recent  ^B browse  ^L path",
                t.dim.patch(t.panel),
            );
        }
        Overlay::Form(form) => form_view(buf, area, app, form),
        Overlay::ProjectFiles(s) => super::project_files::project_files(buf, area, app, s),
        Overlay::Group(g) => group_view(buf, area, app, g),
        Overlay::Usage(scroll) => usage(buf, area, app, *scroll),
        Overlay::UsageChooser { row, .. } => usage_chooser(buf, area, app, *row),
        Overlay::Pair(code) => pair(buf, area, app, code),
        Overlay::Memory(m) => super::super::sheets::memory(buf, area, app, m),
        Overlay::Thread(s) => super::thread::thread_details(buf, area, app, s, block),
        Overlay::Plan(p) => super::plan::plan(buf, area, app, p),
        Overlay::CutIn(c) => super::work::cut_in(buf, area, app, c),
        Overlay::AllWork(p) => super::super::sheets::all_work(buf, area, app, p),
        Overlay::DevServers(sheet) => super::dev_servers::dev_servers(buf, area, app, sheet),
        Overlay::Details(l) => super::super::sheets::details(buf, area, app, l),
        Overlay::Routine(f) => super::super::sheets::routine(buf, area, f),
        Overlay::Computer(page) => super::super::sheets::computer(buf, area, app, page),
        Overlay::Library(l) => super::super::sheets::library(buf, area, app, l),
        Overlay::Gear(g) => super::super::sheets::gear(buf, area, app, g),
        Overlay::Market(m) => super::super::sheets::market(buf, area, app, m),
        Overlay::Agent(a) => super::super::sheets::agent(buf, area, app, a),
        Overlay::Fields(f) => super::super::sheets::fields(buf, area, f),
        Overlay::KeyImport(i) => super::super::sheets::key_import(buf, area, app, i),
        Overlay::Skill(s) => super::skill::skill(buf, area, app, s),
        Overlay::Connector(p) => super::connector::connector(buf, area, p),
        Overlay::Analytics(s) => super::analytics::analytics(buf, area, s),
        Overlay::Network(n) => super::network::network(buf, area, n),
        Overlay::Mcp(s) => super::mcp_access::mcp_access(buf, area, s),
        Overlay::WhatsNew(s) => super::whats_new::whats_new(buf, area, s),
        Overlay::Workflows(sheet) => super::workflows::workflows(buf, area, app, sheet),
        Overlay::Kofi(s) => super::kofi::kofi(buf, area, s),
    }
}

/// A one-line text field. A search shows "/ " first, unless the caller drew its own prefix
/// (the folder path, with an empty placeholder).
pub(in crate::tui) fn field_line(buf: &mut Buffer, r: Rect, y: u16, e: &Editor, placeholder: &str, active: bool) {
    input_line(buf, r, y, e, placeholder, active, !placeholder.is_empty());
}

pub(in crate::tui) fn input_line(
    buf: &mut Buffer,
    r: Rect,
    y: u16,
    e: &Editor,
    placeholder: &str,
    active: bool,
    search: bool,
) {
    let t = theme();
    let x = if search { put(buf, r.x, y, 2, "/ ", t.dim.patch(t.panel)) } else { r.x };
    if e.text.is_empty() {
        if active {
            set_cursor(Position::new(x, y));
        }
        let hint = super::super::l10n::tr(placeholder);
        put(buf, x, y, r.right().saturating_sub(x), hint.as_ref(), t.dim.patch(t.panel));
    } else {
        let room = usize::from(r.right().saturating_sub(x + 1));
        let text = e.text.replace('\n', " ");
        let before = w(&e.text[..e.cursor]);
        let skip = before.saturating_sub(room);
        let shown: String = text.chars().skip(skip).collect();
        put(buf, x, y, u(room), &shown, t.bold.patch(t.panel));
        if active {
            set_cursor(Position::new(x + u(before - skip), y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{Dir, FolderMode, FolderPicker, screen, test_app};

    #[test]
    fn folder_rows_stop_above_the_footer_with_the_error_and_loading_lines() {
        let mut app = test_app();
        let dirs = (0..30)
            .map(|i| Dir { name: format!("project-{i:02}"), path: format!("/p/project-{i:02}"), git: false })
            .collect();
        let picker = Overlay::Folder(FolderPicker {
            request_id: String::new(),
            mode: FolderMode::Browse,
            recent: vec![],
            remembers: false,
            busy: true,
            path: "/p".to_owned(),
            parent: None,
            dirs,
            query: Editor::default(),
            cursor: 0,
            error: Some("Could not read the folder".to_owned()),
        });
        let area = Rect::new(0, 0, 100, 30);
        let lines = screen(area, |buf| overlay(buf, area, &mut app, &picker, None));
        let footer = lines.iter().position(|l| l.contains("↵ use")).expect("the footer is drawn");
        assert!(lines[footer + 1].contains("→ open"), "the key line stays intact");
        let last_row = lines.iter().rposition(|l| l.contains("▸ project-")).expect("rows are drawn");
        assert!(last_row < footer - 1, "the rows end a line above the footer");
    }
}
