//! The keys sheet.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::super::app::HelpSheet;
use super::super::l10n::tr;
use super::super::md::{width as w, wrap};
use super::buffer::{centered, frame_box, put_line};
use super::foot::keys_foot;
use super::overlay::field_line;
use super::style::theme;

/// The key of the page of every bot's work: listed only while some bot has a live or waiting task or an open plan.
const WORK_KEY: &str = "E";

/// Where a key works, the key and what it does: a few words, so that all of them stand on one page of a wide window.
const HELP: [(&str, &str, &str); 95] = [
    ("Move", "k j  ↑ ↓", "Previous / next bot"),
    ("Move", "[ ]", "Previous / next bot"),
    ("Move", "1…9", "Go to bot 1–9"),
    ("Move", "!", "Next bot that needs you"),
    ("Move", "u", "Next unread bot"),
    ("Move", "^k", "Go to"),
    ("Move", "tab  h l", "Bots ⇄ chat"),
    ("Move", "^d ^u", "Half a page down / up"),
    // interface-text-ok: the keys' own names, as keyboards print them
    ("Move", "PgDn PgUp", "Scroll"),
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
    ("Chat", "V", "Apply permissions now"),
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
    ("Bots", "*", "Make / remove lead"),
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
    ("Bots", "Z", "Browser"),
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

/// The cells a key gets before what it does.
const KEY: usize = 12;

/// The cells of a column: a key, then what it does on one line in most languages.
const COLUMN: u16 = 38;

/// The keys, down as many columns as have room for most of them on a line, what each does whole; `work`: some bot has a
/// live or waiting task or an open plan, so `E` has a page to open. More than fit scroll.
pub(super) fn help(buf: &mut Buffer, area: Rect, sheet: &HelpSheet, work: bool) {
    let t = theme();
    let r = centered(area, 120, 43);
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Keys").as_ref(), t.text)));
    field_line(buf, inner, inner.y, &sheet.filter, "Search", true);
    let q = sheet.filter.text.to_lowercase();
    let columns = (inner.width / COLUMN).max(1);
    let width = inner.width / columns;
    let keys: Vec<(&str, Vec<Line>)> = HELP
        .iter()
        .filter(|(_, k, _)| work || *k != WORK_KEY)
        // By the words it shows, or by their English.
        .filter(|(_, k, d)| [*d, *k, &*tr(d), &*tr(k)].iter().any(|text| text.to_lowercase().contains(&q)))
        .map(|(section, key, does)| {
            let key = tr(key);
            let key = Span::styled(format!("{key}{}", " ".repeat(KEY.saturating_sub(w(&key)).max(1))), t.bold);
            let does = Span::styled(tr(does).into_owned(), t.secondary);
            (*section, wrap(&[does], usize::from(width) - 1, &[key], &[Span::raw(" ".repeat(KEY))]))
        })
        .collect();
    let list = Rect { y: inner.y + 2, height: inner.height.saturating_sub(2), ..inner };
    let all = flow(&keys, usize::from(list.height).saturating_sub(2)).len() <= usize::from(columns);
    let body = keys_foot(buf, list, None, if all { "esc close" } else { "↑↓ scroll · esc close" });
    // As tall as holds them all in those columns: they scroll together. One column, each under a heading, is the most.
    let shown = usize::from(body.height);
    let lines: usize = keys.iter().map(|(_, lines)| lines.len()).sum();
    let mut heights = shown.max(lines / usize::from(columns))..=shown.max(lines + 2 * keys.len());
    let height = heights.find(|h| flow(&keys, *h).len() <= usize::from(columns)).unwrap_or(shown);
    sheet.scroll.max.set(height - shown);
    sheet.scroll.page.set(shown);
    let from = sheet.scroll.at();
    for (x, column) in (body.x..).step_by(usize::from(width)).zip(flow(&keys, height)) {
        for (y, line) in (body.top()..body.bottom()).zip(column.iter().skip(from)) {
            put_line(buf, x, y, width - 1, line);
        }
    }
}

/// `keys`, each with its section, down columns of at most `height` rows, every section and column under its name.
fn flow<'a>(keys: &[(&str, Vec<Line<'a>>)], height: usize) -> Vec<Vec<Line<'a>>> {
    let mut columns: Vec<Vec<Line>> = vec![];
    let mut under = "";
    for (section, lines) in keys {
        let heading = if *section == under { 0 } else { 2 };
        if columns.last().is_none_or(|column| column.len() + heading + lines.len() > height) {
            columns.push(vec![]);
            under = "";
        }
        let Some(column) = columns.last_mut() else { continue };
        if *section != under {
            if !column.is_empty() {
                column.push(Line::default());
            }
            let name = tr(section).to_uppercase();
            column.push(Line::from(Span::styled(name, theme().dim.add_modifier(Modifier::BOLD))));
            under = section;
        }
        column.extend(lines.iter().cloned());
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::{
        app::{Editor, screen},
        l10n::set_language,
    };

    #[test]
    fn a_key_is_found_by_the_words_shown_or_their_english() {
        set_language("zh-Hant");
        let area = Rect::new(0, 0, 80, 43);
        let found = |typed: &str| {
            let sheet = HelpSheet { filter: Editor::with(typed), ..HelpSheet::default() };
            let lines = screen(area, |buf| help(buf, area, &sheet, true));
            // A wide letter's second cell reads as a space.
            lines.iter().any(|line| line.replace(' ', "").contains("P配對手機"))
        };
        assert_eq!(["配對手機", "pair phone", "rewind"].map(found), [true, true, false]);
    }

    #[test]
    fn every_key_and_what_it_does_is_reached_by_scrolling_a_narrow_window() {
        let area = Rect::new(0, 0, 40, 16);
        let mut sheet = HelpSheet::default();
        let mut seen = String::new();
        loop {
            seen.push_str(&screen(area, |buf| help(buf, area, &sheet, true)).join("\n"));
            if sheet.scroll.at() == sheet.scroll.max.get() {
                break;
            }
            sheet.scroll.top = Some(sheet.scroll.at() + 1);
        }
        let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let seen: std::collections::HashSet<_> = words(&seen).into_iter().collect();
        for (_, key, does) in HELP {
            for word in words(key).into_iter().chain(words(does)) {
                assert!(seen.contains(&word), "{key}: {word}");
            }
        }
    }

    #[test]
    fn what_a_key_does_is_a_few_words_in_every_language() {
        for language in ["en", "zh", "zh-Hant", "ja", "ko", "fr", "de", "es", "pt-BR", "ru", "it"] {
            set_language(language);
            for (_, key, does) in HELP {
                assert!(w(&tr(key)) < KEY && w(&tr(does)) <= 26, "{language}: {} {}", tr(key), tr(does));
            }
        }
    }
}
