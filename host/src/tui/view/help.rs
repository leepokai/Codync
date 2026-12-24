//! The keys sheet.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use super::super::app::Editor;
use super::super::l10n::{fill, keys, tr};
use super::super::md::truncate;
use super::buffer::{centered, frame_box, put, u};
use super::overlay::field_line;
use super::style::theme;

/// The key of the page of every bot's work: listed only while some bot has a live or waiting task or an open plan.
const WORK_KEY: &str = "E";

/// Where a key works, the key and what it does: a few words, for a column has room for 26 letters (13 Chinese ones).
const HELP: [(&str, &str, &str); 92] = [
    ("Move", "k j  ↑ ↓", "Previous / next bot"),
    ("Move", "[ ]", "Previous / next bot"),
    ("Move", "1…9", "Go to bot 1–9"),
    ("Move", "!", "Next bot that needs you"),
    ("Move", "u", "Next unread bot"),
    ("Move", "^k", "Go to"),
    ("Move", "tab  h l", "Bots ⇄ chat"),
    ("Move", "^d ^u", "Half a page down / up"),
    ("Move", "g G", "Top / bottom"),
    ("Chat", "i  ↵", "Type"),
    ("Chat", "y", "Allow once"),
    ("Chat", "a", "Always allow"),
    ("Chat", "n", "Reject"),
    ("Chat", "N", "Reject and say why"),
    ("Chat", "1…9", "Choose an answer"),
    ("Chat", "p", "Project settings"),
    ("Chat", "n", "Not now"),
    ("Chat", "s", "Stop / cancel the resend"),
    ("Chat", "esc esc", "Stop"),
    ("Chat", "S", "Queued: send now"),
    ("Chat", "D  Y", "Queued: remove / edit"),
    ("Chat", "B", "Details"),
    ("Chat", "X", "Stop background task"),
    ("Chat", ">", "Show steps"),
    ("Chat", "c", "Copy the last reply"),
    ("Chat", "C", "Open connection request"),
    ("Chat", "F", "Try again / continue"),
    ("Chat", "r", "Reply"),
    ("Chat", "v", "Select a message"),
    ("Chat", "j k  ↵", "Selected: move / reply"),
    ("Chat", "1…6", "Selected: react"),
    ("Chat", "f", "Selected: download"),
    ("Chat", "o", "Artifact: open in browser"),
    ("Chat", "o", "Selected: show all of it"),
    ("Chat", "o O", "Selected: open its thread"),
    ("Chat", "q", "Selected: show the quote"),
    ("Chat", "z", "Selected: rewind to it"),
    ("Chat", "e K", "Handoff: edit / keep chat"),
    ("Chat", "A", "Failure: add a fallback"),
    ("Chat", "↵", "Open bots' conversation"),
    ("Chat", "p", "Private chat"),
    ("Chat", "↵", "Open the plan's thread"),
    ("Chat", "/  ^f", "Find in the chat"),
    ("Chat", "esc", "Cancel reply"),
    ("Type", "↵", "Send"),
    ("Type", "⇧↵ alt↵ ^j", "New line"),
    ("Type", "esc", "Back"),
    ("Type", "^c", "Clear the message"),
    ("Type", "^a ^e", "Line start / end"),
    ("Type", "alt b / f", "Word left / right"),
    ("Type", "^w ^u", "Delete word / line"),
    ("Type", "@name", "Group: ask only that bot"),
    ("Type", "/", "Commands and skills"),
    ("Bots", "n", "New bot"),
    ("Bots", "m", "New group chat"),
    ("Bots", "e", "Settings"),
    ("Bots", "I", "Lead agent"),
    ("Bots", "*", "Make it the lead"),
    ("Bots", "p", "Pin / unpin"),
    ("Bots", "alt ↑ ↓", "Move section up / down"),
    ("Bots", "J K", "Move bot down / up"),
    ("Bots", "w", "Move to section"),
    ("Bots", "W", "Rename / remove section"),
    ("Bots", WORK_KEY, "Every bot's work"),
    ("Bots", "z", "Fold / unfold section"),
    ("Bots", "H", "Unhide"),
    ("Bots", "M", "Memory"),
    ("Bots", "^k", "New session"),
    ("Bots", "R", "Details"),
    ("Bots", "f", "Workflows"),
    ("Bots", "↵ X", "Task: open / stop"),
    ("Bots", "F C D A", "Task: order, drop, retry"),
    ("Bots", "i S D", "Thread: type, send, remove"),
    ("Bots", "tab ↵", "Thread: cards and files"),
    ("Bots", "b F", "Switch back / follow bot"),
    ("Bots", "P ← →", "Plan and its versions"),
    ("Bots", "l ↵", "Thread: links"),
    ("Bots", "O", "Computer"),
    ("Bots", "L", "Library"),
    ("Bots", "⇧← ⇧→", "Switch between its pages"),
    ("Bots", "A", "Extensions"),
    ("Bots", "x", "Delete"),
    ("View", "b", "Narrow list of bots"),
    ("View", "U", "Usage"),
    ("View", "P", "Pair phone"),
    ("View", "N", "Network"),
    ("View", "^k", "Usage analytics"),
    ("View", "^k", "Language"),
    ("View", "esc", "Close"),
    ("View", "q", "Quit"),
    ("Mouse", "click", "Open"),
    ("Mouse", "wheel", "Scroll"),
];

/// The keys; `work`: some bot has a live or waiting task or an open plan, so `E` has a page to open.
pub(super) fn help(buf: &mut Buffer, area: Rect, filter: &Editor, work: bool) {
    let t = theme();
    // Two columns fit everything from 43 rows up; shorter windows get a third.
    let r = centered(area, if area.height >= 43 { 82 } else { 122 }, 41);
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Keys").as_ref(), t.text)));
    field_line(buf, inner, inner.y, filter, "Search", true);
    let q = filter.text.to_lowercase();
    let items: Vec<&(&str, &str, &str)> = HELP
        .iter()
        .filter(|(_, k, _)| work || *k != WORK_KEY)
        // By the words it shows, or by their English.
        .filter(|(_, k, d)| [*d, *k, &*tr(d), &*tr(k)].iter().any(|text| text.to_lowercase().contains(&q)))
        .collect();
    // As many 38-wide columns as fit; what doesn't fit is counted in the footer.
    let cols = (inner.width / 38).max(1);
    let col_w = inner.width / cols;
    let rows = usize::from(inner.height.saturating_sub(3));
    let total = items.len();
    let (mut col, mut y, mut section, mut shown) = (0u16, inner.y + 2, "", 0usize);
    for (sec, k, d) in items {
        let need = if *sec == section { 1 } else { 2 + u16::from(!section.is_empty()) };
        if y + need > inner.y + 2 + u(rows) {
            if col + 1 == cols {
                break;
            }
            col += 1;
            y = inner.y + 2;
            section = "";
        }
        let x = inner.x + col * col_w;
        if *sec != section {
            if !section.is_empty() {
                y += 1;
            }
            put(buf, x, y, col_w, &tr(sec).to_uppercase(), t.dim.patch(t.panel).add_modifier(Modifier::BOLD));
            y += 1;
            section = sec;
        }
        put(buf, x, y, 11, &tr(k), t.bold.patch(t.panel));
        let room = col_w.saturating_sub(13);
        put(buf, x + 12, y, room, &truncate(&tr(d), usize::from(room)), t.secondary.patch(t.panel));
        y += 1;
        shown += 1;
    }
    let mut foot = keys("esc close");
    if shown < total {
        let more = fill(&tr("{count} more: type to filter"), &[("count", &(total - shown).to_string())]);
        foot = format!("{more} · {foot}");
    }
    put(buf, inner.x, inner.bottom() - 1, inner.width, &foot, t.dim.patch(t.panel));
}

#[cfg(test)]
mod tests {
    use super::super::super::{app::screen, l10n::set_language};
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn a_key_is_found_by_the_words_shown_or_their_english() {
        set_language("zh-Hant");
        let area = Rect::new(0, 0, 80, 43);
        let found = |typed: &str| {
            let lines = screen(area, |buf| help(buf, area, &Editor::with(typed), true));
            // A wide letter's second cell reads as a space.
            lines.iter().any(|line| line.replace(' ', "").contains("P配對手機"))
        };
        assert_eq!(["配對手機", "pair phone", "rewind"].map(found), [true, true, false]);
    }

    #[test]
    fn every_row_fits_its_column_in_every_language() {
        for language in ["en", "zh", "zh-Hant", "ja", "ko", "fr", "de", "es", "pt-BR", "ru", "it"] {
            set_language(language);
            for (_, key, _) in HELP {
                assert!(tr(key).width() < 12, "{language}: {}", tr(key));
            }
            for (width, height) in [(84, 43), (124, 30)] {
                let area = Rect::new(0, 0, width, height);
                let lines = screen(area, |buf| help(buf, area, &Editor::default(), true));
                // Not the one of a range of keys, "1…9".
                let cut: Vec<_> = lines.iter().filter(|line| line.replace("1…", "").contains('…')).collect();
                assert!(cut.is_empty(), "{language}, {width} wide: {cut:#?}");
            }
        }
    }
}
