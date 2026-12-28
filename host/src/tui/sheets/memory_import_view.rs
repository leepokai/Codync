//! Import from Claude Code: its notes grouped by type, each with a box to pick it.

use super::{Buffer, Rect, paged, put, put_text, theme};
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::{IMPORT_TYPES, Import, ImportNote, Scroll};
use crate::tui::view::entries;

pub fn draw(buf: &mut Buffer, body: Rect, import: &Import, scroll: &Scroll) {
    let palette = theme();
    paged(buf, body, scroll, |buf, r| {
        put(buf, r.x, r.y, r.width, &tr("Import from Claude Code"), palette.text.patch(palette.panel));
        let (mut y, mut on) = (r.y + 2, r.y..r.y);
        let says = |buf: &mut Buffer, text: &str, style: ratatui::style::Style| {
            put_text(buf, Rect { y, height: r.height - 2, ..r }, &tr(text), style.patch(palette.panel))
        };
        let Some(notes) = &import.notes else {
            let end = says(buf, "Loading…", palette.dim);
            return (on, end);
        };
        if notes.is_empty() {
            let end = says(buf, "Claude Code has no memory for this bot's folders.", palette.secondary);
            return (on, end);
        }
        let mut first = 0;
        for group in notes.chunk_by(|a, b| a.kind == b.kind) {
            let heading = IMPORT_TYPES.iter().find(|(k, _)| *k == group[0].kind).map_or("Project", |(_, h)| h);
            put(buf, r.x, y, r.width, &tr(heading), palette.bold.patch(palette.panel));
            y += 1;
            // Past the group's end none of its notes is the picked one.
            let picked = import.cursor.checked_sub(first).filter(|at| *at < group.len());
            let rows = entries(buf, r, &mut y, group.iter().map(entry), picked.unwrap_or(usize::MAX));
            if picked.is_some() {
                on = rows;
            }
            first += group.len();
        }
        (on, y)
    });
}

/// A note's box, and its words: what it says, how long it is and the name it gets here.
fn entry(note: &ImportNote) -> (String, String) {
    let done = if note.imported { format!(" · {}", tr("Imported")) } else { String::new() };
    let mark = if note.picked { "[x] " } else { "[ ] " };
    let tokens = fill(&tr("{tokens} tokens"), &[("tokens", &note.tokens.to_string())]);
    (mark.to_owned(), format!("{} · {tokens} · → {}{done}", note.description, note.to))
}
