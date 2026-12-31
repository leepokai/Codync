//! Overlays over the dimmed screen, and their text fields.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::super::app::{App, Editor, Overlay, tilde};
use super::super::l10n::{keys, tr};
use super::super::md::{truncate, truncate_path, width as w, wrap};
use super::buffer::{centered, dim_all, frame_box, put, put_text, restyle, rput, scroll_lines, u, window};
use super::foot::keys_foot;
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
    let ovs = std::mem::take(&mut app.overlays);
    if let Some(top) = ovs.last() {
        overlay(buf, area, app, top);
    }
    app.overlays = ovs;
}

pub(super) fn overlay(buf: &mut Buffer, area: Rect, app: &mut App, top: &Overlay) {
    match top {
        Overlay::Goto(g) => {
            let items = app.goto_items(g);
            goto(buf, area, app, g, &items);
        }
        Overlay::Help(sheet) => help(buf, area, sheet, app.any_work()),
        Overlay::LeadAgent(scroll) => super::lead_agent::lead_agent(buf, area, scroll),
        Overlay::Confirm(c) => {
            let t = theme();
            // The title already includes a bot or device name. Translating it
            // here would also translate a name that is itself a phrase.
            let detail = tr(&c.detail);
            let note = keys(&c.note);
            // All of it shows, over as many lines as it takes, and the box grows with it: this can't be undone.
            let width = centered(area, 62, 0).width.saturating_sub(4);
            let texts = [
                (c.title.as_str(), t.red.add_modifier(Modifier::BOLD)),
                (detail.as_ref(), t.text),
                (note.as_str(), t.secondary),
            ];
            let lines: Vec<Line<'static>> = texts
                .into_iter()
                .flat_map(|(text, style)| {
                    wrap(&[Span::styled(text.to_owned(), style.patch(t.panel))], usize::from(width), &[], &[])
                })
                .collect();
            // A free line, the buttons and another under them, in a frame.
            let r = centered(area, 62, u(lines.len() + 5));
            let inner = frame_box(buf, r, t.red, t.panel, None);
            let above = Rect { height: inner.height.saturating_sub(3), ..inner };
            scroll_lines(buf, above, &lines, &c.scroll);
            let buttons = above.bottom() + 1;
            let danger = if t.color {
                Style::default().fg(t.on_color).bg(rgb(0xF0A7A7)).add_modifier(Modifier::BOLD)
            } else {
                t.sel
            };
            let mut at = Position::new(inner.x, buttons);
            // The line under them takes what a language's words leave no room for.
            let mut button = |words: &str, style: Style| {
                if at.x + u(w(words)) > inner.right() {
                    at = Position::new(inner.x, buttons + 1);
                }
                at.x = put(buf, at.x, at.y, inner.right().saturating_sub(at.x), words, style) + 1;
            };
            button(&format!(" ↵ {} ", tr(c.button)), danger);
            button(&format!(" esc {} ", tr("Cancel")), t.text.patch(t.btn).add_modifier(Modifier::BOLD));
            if c.scroll.max.get() > 0 {
                button("↑↓", t.dim.patch(t.panel));
            }
        }
        Overlay::NewBot(n) => new_bot_view(buf, area, n),
        Overlay::Folder(p) => {
            let t = theme();
            let matches = App::folder_matches(p);
            let r = centered(area, 74, 22);
            let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Choose workspace").as_ref(), t.text)));
            let shown = tilde(&p.path, &app.home);
            let chosen = matches.get(p.cursor).map_or(shown.clone(), |d| tilde(&d.path, &app.home));
            let picks = format!("{}: {chosen}", keys("↵ use this folder"));
            let foot = "→ open · ← back · . current folder · ^r recent · ^b browse · ^l path";
            let body = keys_foot(buf, inner, Some((picks.into(), t.text)), foot);
            // A free line over the rows and one under them, where the window has any to spare.
            let free = u16::from(body.height > 5);
            let bottom = body.bottom().saturating_sub(free);
            let no_recent = p.mode == crate::tui::app::FolderMode::Recent && !p.busy && p.recent.is_empty();
            let path = match p.mode {
                crate::tui::app::FolderMode::Recent if no_recent => keys("^b browse other folders"),
                crate::tui::app::FolderMode::Recent => tr("Recent workspaces").into_owned() + " ",
                crate::tui::app::FolderMode::Path => tr("Enter folder path").into_owned() + " ",
                crate::tui::app::FolderMode::Browse => truncate_path(&shown, usize::from(inner.width / 2)),
            };
            let x = put(buf, inner.x, inner.y, inner.width, &path, t.secondary.patch(t.panel));
            let mut y = inner.y + 1 + free;
            if !no_recent {
                // On a line of its own where the words before it take more than half of theirs.
                let beside = Rect { x, width: inner.right().saturating_sub(x), height: 1, ..inner };
                let under = Rect { y: inner.y + 1, height: 1, ..inner };
                let field = if beside.width >= inner.width / 2 { beside } else { under };
                field_line(buf, field, field.y, &p.query, "", true);
                y = y.max(field.bottom());
            }
            if let Some(e) = &p.error {
                let above = Rect { y, height: (bottom.saturating_sub(y) / 2).max(1), ..inner };
                y = put_text(buf, above, &tr(e), t.red.patch(t.panel));
            }
            if p.busy {
                put(buf, inner.x, y, inner.width, &tr("Loading…"), t.dim.patch(t.panel));
                y += 1;
            }
            // The rows fill what the error and loading lines leave above the footer, never past it.
            let list_h = usize::from(bottom.saturating_sub(y));
            for (i, d) in matches.iter().enumerate().skip(window(p.cursor, list_h)).take(list_h) {
                let sel = i == p.cursor;
                let base = if sel { t.sel } else { t.panel };
                if sel {
                    restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
                }
                put(buf, inner.x, y, 2, "▸", t.secondary.patch(base));
                let mark = if d.git { tr("Git repository") } else { "".into() };
                let end = rput(buf, inner.x + 2, inner.right(), y, &mark, t.dim.patch(base)) - u16::from(d.git);
                let name = if sel { t.bold } else { t.text }.patch(base);
                put(buf, inner.x + 2, y, end - inner.x - 2, &format!("{}/", d.name), name);
                y += 1;
            }
        }
        Overlay::Form(form) => form_view(buf, area, app, form),
        Overlay::ProjectFiles(s) => super::project_files::project_files(buf, area, app, s),
        Overlay::Group(g) => group_view(buf, area, app, g),
        Overlay::Usage(scroll) => usage(buf, area, app, scroll),
        Overlay::UsageChooser { row, .. } => usage_chooser(buf, area, app, *row),
        Overlay::Pair(code) => pair(buf, area, app, code),
        Overlay::Memory(m) => super::super::sheets::memory(buf, area, app, m),
        Overlay::Thread(s) => super::thread::thread_details(buf, area, app, s),
        Overlay::Plan(p) => super::plan::plan(buf, area, app, p),
        Overlay::TaskWords(p) => super::task_words::task_words(buf, area, app, p),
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
        Overlay::Browsers { row, details } => super::browser::sessions(buf, area, app, *row, details.as_ref()),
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
        // The one sentence of this app's own that may end in `…`: it goes with the first letter typed.
        let room = r.right().saturating_sub(x);
        put(buf, x, y, room, &truncate(&tr(placeholder), usize::from(room)), t.dim.patch(t.panel));
    } else {
        let room = usize::from(r.right().saturating_sub(x + 1));
        let text = e.text.replace('\n', " ");
        // As much of its start is left out as keeps the cursor on screen; a character of two cells goes as one.
        let before = &text[..e.cursor];
        let hidden = before.char_indices().map(|(at, _)| at).find(|&at| w(&before[at..]) <= room);
        let hidden = hidden.unwrap_or(e.cursor);
        put(buf, x, y, u(room), &text[hidden..], t.bold.patch(t.panel));
        if active {
            set_cursor(Position::new(x + u(w(&before[hidden..])), y));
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
        let lines = screen(area, |buf| overlay(buf, area, &mut app, &picker));
        let footer = lines.iter().position(|l| l.contains("↵ use")).expect("the footer is drawn");
        assert!(lines[footer + 1].contains("→ open"), "the key line stays intact");
        let last_row = lines.iter().rposition(|l| l.contains("▸ project-")).expect("rows are drawn");
        assert!(last_row < footer - 1, "the rows end a line above the footer");
    }

    #[test]
    fn a_field_of_two_cell_characters_keeps_its_cursor_and_what_is_typed_on_screen() {
        let mut typed = Editor::default();
        typed.insert("把文字超出底色的地方全部修好");
        let area = Rect::new(0, 0, 11, 1);
        let mut buf = Buffer::empty(area);
        input_line(&mut buf, area, 0, &typed, "Name", true, false);
        let shown: String = (0..area.width).map(|x| buf[(x, 0)].symbol()).collect();
        assert_eq!(shown.replace(' ', ""), "方全部修好", "its end, whole characters: {shown}");
        assert_eq!(super::super::take_cursor(), Some(Position::new(10, 0)), "right after them");
    }
}
