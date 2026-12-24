//! Import from Claude Code: its notes grouped by type, each with a box to pick it.

use super::{Buffer, Rect, put, row, theme, u, window};
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::{IMPORT_TYPES, Import};

pub fn draw(buf: &mut Buffer, body: Rect, import: &Import) {
    let palette = theme();
    let muted = palette.secondary.patch(palette.panel);
    put(buf, body.x, body.y, body.width, &tr("Import from Claude Code"), palette.text.patch(palette.panel));
    let Some(notes) = &import.notes else {
        put(buf, body.x, body.y + 2, body.width, &tr("Loading…"), palette.dim.patch(palette.panel));
        return;
    };
    if notes.is_empty() {
        put(buf, body.x, body.y + 2, body.width, &tr("Claude Code has no memory for this bot's folders."), muted);
        return;
    }
    // One line a note, its type's heading over the first of each type.
    let mut lines = Vec::new();
    for (index, note) in notes.iter().enumerate() {
        if index == 0 || notes[index - 1].kind != note.kind {
            let heading = IMPORT_TYPES.iter().find(|(k, _)| *k == note.kind).map_or("Project", |(_, h)| h);
            lines.push(Err(heading));
        }
        lines.push(Ok(index));
    }
    let at = lines.iter().position(|l| *l == Ok(import.cursor)).unwrap_or(0);
    let height = usize::from(body.height.saturating_sub(2));
    for (position, line) in lines.iter().skip(window(at, height)).take(height).enumerate() {
        let y = body.y + 2 + u(position);
        match *line {
            Err(heading) => {
                put(buf, body.x, y, body.width, &tr(heading), palette.bold.patch(palette.panel));
            }
            Ok(index) => {
                let note = &notes[index];
                let base = row(buf, body, y, index == import.cursor);
                let mark = if note.picked { "[x]" } else { "[ ]" };
                let done = if note.imported { format!(" · {}", tr("Imported")) } else { String::new() };
                let tokens = fill(&tr("{tokens} tokens"), &[("tokens", &note.tokens.to_string())]);
                let text = format!("{mark} {} · {tokens} · → {}{done}", note.description, note.to);
                put(buf, body.x, y, body.width, &text, palette.text.patch(base));
            }
        }
    }
}
