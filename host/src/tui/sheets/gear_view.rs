//! What an agent already brings, read only. One list, so the cursor scrolls rows that do not fit.

use super::{
    App, Buffer, Rect, Style, centered, fill, frame_box, keys_foot, paged, put, put_text, row, rput, text_lines, theme,
    u, under, w,
};
use crate::tui::l10n::tr;
use crate::tui::manage::{Gear, GearRow, Mcp, McpState};
use crate::tui::view::when;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, gear: &Gear) {
    let t = theme();
    let frame = centered(area, 90, 28);
    let title = app.agent_name(&gear.backend);
    let inner = frame_box(buf, frame, t.text, t.panel, Some((&title, t.text)));
    let body = keys_foot(buf, inner, None, &footer_keys(gear));
    // Over the rows stand the sheet's own words, or on the page with them where they would leave the rows no room.
    let head = head_height(body.width, gear);
    let stays = body.height >= head + ROWS;
    if stays {
        draw_head(buf, body, gear);
    }
    let rows = gear.rows();
    let cursor = gear.cursor.min(rows.len().saturating_sub(1));
    paged(buf, if stays { under(body, head) } else { body }, &gear.scroll, |buf, r| {
        if !stays {
            draw_head(buf, r, gear);
        }
        let mut y = if stays { r.y } else { r.y + head };
        let mut on = r.y..r.y;
        for (i, line) in rows.iter().enumerate() {
            let end = draw_row(buf, under(r, y - r.y), gear, line, i == cursor);
            if i == cursor {
                on = y..end;
            }
            y = end;
        }
        (on, y)
    });
}

/// The rows the list keeps under the sheet's own words.
const ROWS: u16 = 4;

/// What the sheet is about and the login it shows, each over a free line.
fn head_lines(width: u16, gear: &Gear) -> Vec<(String, Style)> {
    let t = theme();
    let mut head = vec![(tr("What the agent brings").into_owned(), t.secondary)];
    if !matches!(gear.mcp, Mcp::Unsupported) {
        head.push((format!("{}  ◂ {} ▸", tr("Login profile"), gear.login_name()), t.bold));
    }
    let lines = |(text, style): (String, Style)| {
        let mut lines = text_lines(&text, width, usize::MAX);
        lines.push(String::new());
        lines.into_iter().map(move |line| (line, style))
    };
    head.into_iter().flat_map(lines).collect()
}

fn head_height(width: u16, gear: &Gear) -> u16 {
    u(head_lines(width, gear).len())
}

fn draw_head(buf: &mut Buffer, r: Rect, gear: &Gear) {
    for (y, (line, style)) in (r.y..r.bottom()).zip(head_lines(r.width, gear)) {
        put(buf, r.x, y, r.width, &line, style.patch(theme().panel));
    }
}

/// Draws `line` from the top of `r`; returns the row after it. What this app says shows whole, and so does the picked row.
fn draw_row(buf: &mut Buffer, r: Rect, gear: &Gear, line: &GearRow, picked: bool) -> u16 {
    let t = theme();
    let write = |buf: &mut Buffer, width: u16, text: &str, style: Style, whole: bool| {
        let lines = if whole { text_lines(text, width, usize::MAX) } else { vec![text.to_owned()] };
        for (y, line) in (r.y..r.bottom()).zip(&lines) {
            let base = row(buf, r, y, picked);
            put(buf, r.x, y, width, line, style.patch(base));
        }
        (r.y + u(lines.len())).min(r.bottom())
    };
    match line {
        GearRow::Heading(label) => {
            write(buf, r.width, &format!("{}  {}", tr(label), gear.count_of(label)), t.bold, true)
        }
        GearRow::Note if gear.failed => write(buf, r.width, &tr("Couldn't load what this agent brings."), t.red, true),
        GearRow::Note => {
            let note = if gear.lists.is_none() { "Loading…" } else { "None from this agent." };
            write(buf, r.width, &tr(note), t.dim, true)
        }
        GearRow::McpHeading(label) => write(buf, r.width, &format!("MCP · {}", tr(label)), t.bold, true),
        GearRow::McpNote => {
            let (note, style) = match &gear.mcp {
                Mcp::Failed => ("Couldn't load this login's connectors.", t.red),
                Mcp::Loaded { .. } if !gear.login_signed_in() => ("Sign in to see this login's connectors", t.dim),
                Mcp::Loaded { .. } => ("No account connectors on this login", t.dim),
                _ => ("Loading…", t.dim),
            };
            write(buf, r.width, &tr(note), style, true)
        }
        GearRow::McpServer(index) => {
            let Some(server) = gear.server(*index) else { return r.y };
            let style = match server.state {
                McpState::NeedsAuth => t.amber,
                McpState::Failed => t.red,
                _ => t.dim,
            };
            let (state, words) = (tr(server.state.label()), named(&server.name, &server.detail));
            let width = r.width.saturating_sub(u(w(&state)) + 2);
            let end = write(buf, width, &words, t.text, picked);
            rput(buf, r.x + width + 2, r.right(), r.y, &state, style.patch(if picked { t.sel } else { t.panel }));
            end
        }
        GearRow::McpReason(index) => {
            let Some(reason) = gear.server(*index).and_then(|s| s.reason.as_deref()) else { return r.y };
            let r = Rect { x: r.x + 2, width: r.width.saturating_sub(2), ..r };
            put_text(buf, r, &tr(reason), t.secondary.patch(t.panel))
        }
        GearRow::Item(section, index) => {
            let Some(item) = gear.item(*section, *index) else { return r.y };
            write(buf, r.width, &named(&item.name, &item.detail), t.text, picked)
        }
    }
}

fn named(name: &str, detail: &str) -> String {
    if detail.is_empty() { name.to_owned() } else { format!("{name}  {detail}") }
}

fn footer_keys(gear: &Gear) -> String {
    // ↵ says why a server failed; another row has nothing to open.
    let why = if gear.failed_server().is_some() { " · ↵ open" } else { "" };
    match &gear.mcp {
        Mcp::Loaded { checked_at, .. } if *checked_at > 0 => {
            let checked = fill(&tr("Checked {time}"), &[("time", &when(*checked_at))]);
            format!("{checked} · ↑↓ move{why} · ←→ login profile · r refresh · esc close")
        }
        Mcp::Unsupported => "↑↓ move · esc close".to_owned(),
        _ => "↑↓ move · ←→ login profile · r refresh · esc close".to_owned(),
    }
}
