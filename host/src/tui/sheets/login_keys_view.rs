//! The login shell's variables an API key login profile can import: one list, ticked with space.

use super::{
    App, Buffer, Rect, centered, failed, frame_box, keys_foot, put, put_text, row, text_lines, theme, w, window,
};
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::KeyImport;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, i: &KeyImport) {
    let t = theme();
    let frame = centered(area, 90, 28);
    let inner = frame_box(buf, frame, t.text, t.panel, Some((&tr("Import from login shell"), t.text)));
    let hint = tr("Pick the variables this login profile should use. Their values are copied now and kept on {name}.");
    let hint = fill(&hint, &[("name", &app.host)]);
    let keys = if i.importing { "Working…" } else { "↑↓ move · space select · ↵ import · esc back" };
    // A name longer than its row shows whole over the keys while it is picked.
    let picked = i.names.as_deref().and_then(|names| names.get(i.cursor));
    let picked = picked.filter(|name| w(name) + 4 > usize::from(inner.width));
    let note = failed(i.error.as_deref()).or_else(|| picked.map(|name| (name.as_str().into(), t.secondary)));
    let body = keys_foot(buf, inner, note, keys);
    // A window too short for a few names under the hint keeps the names.
    let hinted = text_lines(&hint, body.width, usize::MAX).len() + 4 <= usize::from(body.height);
    let y = if hinted { put_text(buf, body, &hint, t.dim.patch(t.panel)) + 1 } else { body.y };
    let room = usize::from(body.bottom().saturating_sub(y));
    let note = match i.names.as_deref() {
        None => Some("Loading…"),
        Some([]) if i.error.is_none() => Some("Nothing to import."),
        Some(_) => None,
    };
    if let Some(note) = note {
        put(buf, inner.x, y, inner.width, &tr(note), t.dim.patch(t.panel));
    }
    let names = i.names.as_deref().unwrap_or_default();
    for (y, (at, name)) in (y..).zip(names.iter().enumerate().skip(window(i.cursor, room)).take(room)) {
        let base = row(buf, inner, y, at == i.cursor);
        let tick = if i.picked.contains(name) { "[x]" } else { "[ ]" };
        put(buf, inner.x, y, inner.width, &format!("{tick} {name}"), t.text.patch(base));
    }
}
