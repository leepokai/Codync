//! What an agent already brings, read only. One list, so the cursor scrolls rows that do not fit.

use super::{App, Buffer, Rect, Style, centered, fill, footer, frame_box, put, row, rput, theme, truncate, window};
use crate::tui::l10n::tr;
use crate::tui::manage::{Gear, GearRow, Mcp, McpState, ago};

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, gear: &Gear) {
    let t = theme();
    let frame = centered(area, 90, 28);
    let title = app.agent_name(&gear.backend);
    let inner = frame_box(buf, frame, t.text, t.panel, Some((&title, t.text)));
    let mut y = inner.y;
    let bottom = inner.bottom().saturating_sub(2);
    let intro = tr("What the agent brings");
    if y < bottom {
        put(buf, inner.x, y, inner.width, &intro, t.secondary.patch(t.panel));
        y += 2;
    }
    if !matches!(gear.mcp, Mcp::Unsupported) && y < bottom {
        let login = format!("{}  ◂ {} ▸", tr("Login profile"), gear.login_name());
        put(buf, inner.x, y, inner.width, &truncate(&login, usize::from(inner.width)), t.bold.patch(t.panel));
        y += 2;
    }
    let rows = gear.rows();
    let room = usize::from(bottom.saturating_sub(y));
    let cursor = gear.cursor.min(rows.len().saturating_sub(1));
    for (offset, line) in rows.iter().enumerate().skip(window(cursor, room)).take(room) {
        if y >= bottom {
            break;
        }
        let base = row(buf, inner, y, offset == cursor);
        if draw_row(buf, inner, y, gear, line, base) {
            y += 1;
        }
    }
    footer(buf, inner, None, &footer_keys(gear));
}

fn draw_row(buf: &mut Buffer, inner: Rect, y: u16, gear: &Gear, line: &GearRow, base: Style) -> bool {
    let t = theme();
    let width = usize::from(inner.width);
    match line {
        GearRow::Heading(label) => {
            let text = format!("{}  {}", tr(label), gear.count_of(label));
            put(buf, inner.x, y, inner.width, &truncate(&text, width), t.bold.patch(base));
        }
        GearRow::Note => {
            let text = if gear.lists.is_none() && !gear.failed {
                tr("Loading…")
            } else if gear.failed {
                tr("Couldn't load what this agent brings.")
            } else {
                tr("None from this agent.")
            };
            let style = if gear.failed { t.red.patch(base) } else { t.dim.patch(base) };
            put(buf, inner.x, y, inner.width, &truncate(&text, width), style);
        }
        GearRow::McpHeading(label) => {
            let text = format!("MCP · {}", tr(label));
            put(buf, inner.x, y, inner.width, &truncate(&text, width), t.bold.patch(base));
        }
        GearRow::McpNote => {
            let (text, style) = match &gear.mcp {
                Mcp::Failed => (tr("Couldn't load this login's connectors."), t.red.patch(base)),
                Mcp::Loaded { .. } if !gear.login_signed_in() => {
                    (tr("Sign in to see this login's connectors"), t.dim.patch(base))
                }
                Mcp::Loaded { .. } => (tr("No account connectors on this login"), t.dim.patch(base)),
                _ => (tr("Loading…"), t.dim.patch(base)),
            };
            put(buf, inner.x, y, inner.width, &truncate(&text, width), style);
        }
        GearRow::McpServer(index) => {
            let Some(server) = gear.server(*index) else { return false };
            let state = tr(server.state.label());
            let style = match server.state {
                McpState::NeedsAuth => t.amber.patch(base),
                McpState::Failed => t.red.patch(base),
                _ => t.dim.patch(base),
            };
            let rx = rput(buf, inner.right(), y, &state, style);
            let left_w = usize::from(rx.saturating_sub(inner.x).saturating_sub(2));
            let name = if server.detail.is_empty() {
                server.name.clone()
            } else {
                format!("{}  {}", server.name, server.detail)
            };
            put(buf, inner.x, y, u16::try_from(left_w).unwrap_or(0), &truncate(&name, left_w), t.text.patch(base));
        }
        GearRow::McpReason(index) => {
            let Some(reason) = gear.server(*index).and_then(|s| s.reason.as_deref()) else { return false };
            let text = format!("  {reason}");
            put(buf, inner.x, y, inner.width, &truncate(&text, width), t.secondary.patch(base));
        }
        GearRow::Item(section, index) => {
            let Some(item) = gear.item(*section, *index) else { return false };
            let text =
                if item.detail.is_empty() { item.name.clone() } else { format!("{}  {}", item.name, item.detail) };
            put(buf, inner.x, y, inner.width, &truncate(&text, width), t.text.patch(base));
        }
    }
    true
}

fn footer_keys(gear: &Gear) -> String {
    match &gear.mcp {
        Mcp::Loaded { checked_at, .. } if *checked_at > 0 => {
            let checked = fill(&tr("Checked {time}"), &[("time", &ago(*checked_at, crate::store::now_ms()))]);
            format!("{checked}  ←/→ {}  r {}  esc", tr("Login profile"), tr("Refresh"))
        }
        Mcp::Unsupported => "esc".to_owned(),
        _ => format!("←/→ {}  r {}  esc", tr("Login profile"), tr("Refresh")),
    }
}
