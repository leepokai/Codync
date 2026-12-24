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

const HELP: [(&str, &str, &str); 92] = [
    ("MOVE", "j k  ↑ ↓", "next / previous bot"),
    ("MOVE", "[ ]", "previous / next bot"),
    ("MOVE", "1…9", "jump to bot 1–9"),
    ("MOVE", "!", "next bot that needs you"),
    ("MOVE", "u", "next unread bot"),
    ("MOVE", "^k", "go to…"),
    ("MOVE", "tab  h l", "roster ⇄ chat"),
    ("MOVE", "^d ^u", "half page down / up"),
    ("MOVE", "g G", "top / bottom"),
    ("CHAT", "i  ↵", "type a message"),
    ("CHAT", "y", "allow once"),
    ("CHAT", "a", "always allow"),
    ("CHAT", "n", "reject"),
    ("CHAT", "N", "reject and say why"),
    ("CHAT", "1…9", "pick an approval option"),
    ("CHAT", "p  n", "use the project's agent settings / not now (while offered)"),
    ("CHAT", "s", "stop the bot, or cancel a resend that waits for a limit"),
    ("CHAT", "esc esc", "stop the running turn"),
    ("CHAT", "S", "send the next queued message now, or the answer a card waits with"),
    (
        "CHAT",
        "D  Y",
        "take back / edit the last queued message (↑ in an empty box too, or after a stop the stopped one)",
    ),
    ("CHAT", "B", "details: what the bot does in the background"),
    ("CHAT", "X", "stop the one task in the background"),
    ("CHAT", ">", "show / hide the working turn's steps (thinking details on)"),
    ("CHAT", "c", "copy the last reply"),
    ("CHAT", "C", "open connection / login request"),
    ("CHAT", "F", "try a failed routine run again, or continue a stopped bot chain"),
    ("CHAT", "r", "reply to a message"),
    ("CHAT", "v", "pick a message"),
    ("CHAT", "j k  ↵", "picking: move / reply"),
    ("CHAT", "1…6", "picking: react"),
    ("CHAT", "f", "picking: save its files or artifact"),
    ("CHAT", "o", "picking an artifact: open it in the browser"),
    ("CHAT", "o", "picking: show a long message, conclusion, summary or handoff"),
    ("CHAT", "o O", "picking a thread's message: open the thread (O where o unfolds it)"),
    ("CHAT", "q", "picking a quote: show the quoted message"),
    ("CHAT", "z", "picking your message: rewind the chat to it"),
    ("CHAT", "e K", "picking a handoff: edit / keep the chat"),
    ("CHAT", "A", "picking a failure: add a fallback agent"),
    ("CHAT", "↵", "picking a bot message: open its conversation, or its conclusion here"),
    ("CHAT", "p", "in a conversation: the bot's private chat"),
    ("CHAT", "↵", "picking a plan's notice: open the plan thread"),
    ("CHAT", "/  ^f", "find in the chat: ↵ ↓ next · ↑ previous · esc closes"),
    ("CHAT", "esc", "cancel the reply"),
    ("TYPE", "↵", "send"),
    ("TYPE", "⇧↵ alt↵ ^j", "new line"),
    ("TYPE", "esc", "back to NAV"),
    ("TYPE", "^c", "clear the message"),
    ("TYPE", "^a ^e", "line start / end"),
    ("TYPE", "alt b / f", "word left / right"),
    ("TYPE", "^w ^u", "delete word / line"),
    ("TYPE", "@name", "group: ask just that bot"),
    ("TYPE", "/", "commands: /servers, /side, /plan, skills"),
    ("BOTS", "n", "new bot"),
    ("BOTS", "m", "new group chat"),
    ("BOTS", "e", "settings, or edit a group"),
    ("BOTS", "I", "About the lead agent"),
    ("BOTS", "*", "Make lead agent"),
    ("BOTS", "p", "pin / unpin"),
    ("BOTS", "alt ↑ ↓", "move section up / down"),
    ("BOTS", "J K", "move bot down / up"),
    ("BOTS", "w", "move to section"),
    ("BOTS", "W", "rename / remove section"),
    ("BOTS", WORK_KEY, "work: every bot's tasks"),
    ("BOTS", "z", "fold / unfold section"),
    ("BOTS", "H", "unhide, in the Hidden section"),
    ("BOTS", "M", "memory"),
    ("BOTS", "^k session", "new session: fresh agent context; the chat stays"),
    ("BOTS", "R", "details: threads, event box, routines, recent"),
    ("BOTS", "f", "workflows"),
    ("BOTS", "↵ X", "details, on a task: its thread / stop"),
    ("BOTS", "F C D A", "details, on a task: first / cut in / drop / try again"),
    ("BOTS", "i S D", "a task's thread: write to it / send now / take back"),
    ("BOTS", "tab ↵", "a task's thread: pick what it put in the chat / show it there"),
    ("BOTS", "b F", "on a fallback: switch back; a pinned thread: follow the bot"),
    ("BOTS", "P ← →", "a plan thread: its plan / older and newer versions"),
    ("BOTS", "l ↵", "a thread's links (plan, working threads): pick one / open it"),
    ("BOTS", "O", "computer: where it runs, use the computer, other computers"),
    ("BOTS", "L", "library: artifacts and files; open, save, rename"),
    ("BOTS", "⇧← ⇧→", "between details, computer, library, memory and settings"),
    ("BOTS", "A", "extensions, sign-in"),
    ("BOTS", "x", "delete bot or group"),
    ("VIEW", "b", "compact roster"),
    ("VIEW", "U", "usage"),
    ("VIEW", "P", "pair a phone"),
    ("VIEW", "N", "network: your other computers"),
    ("VIEW", "^k share", "share usage analytics on / off"),
    ("VIEW", "^k about", "what usage analytics include"),
    ("VIEW", "language", "app language: follow system or choose a language"),
    ("VIEW", "esc", "close / go back"),
    ("VIEW", "q", "quit; bots keep going"),
    ("MOUSE", "click", "open, press a button"),
    ("MOUSE", "wheel", "scroll under pointer"),
];

/// The cells a key gets before what it does.
const KEY: usize = 12;

/// The keys, down as many columns as have room for most of them on a line, what each does whole; `work`: some bot has a
/// live or waiting task or an open plan, so `E` has a page to open. More than fit scroll.
pub(super) fn help(buf: &mut Buffer, area: Rect, sheet: &HelpSheet, work: bool) {
    let t = theme();
    let r = centered(area, 120, 41);
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Keys").as_ref(), t.text)));
    field_line(buf, inner, inner.y, &sheet.filter, "filter actions and keys", true);
    let q = sheet.filter.text.to_lowercase();
    let columns = (inner.width / 56).max(1);
    let width = inner.width / columns;
    let keys: Vec<(&str, Vec<Line>)> = HELP
        .iter()
        .filter(|(_, k, _)| work || *k != WORK_KEY)
        .filter(|(_, k, d)| q.is_empty() || d.to_lowercase().contains(&q) || k.to_lowercase().contains(&q))
        .map(|(section, key, does)| {
            let key = Span::styled(format!("{key}{}", " ".repeat(KEY.saturating_sub(w(key)).max(1))), t.bold);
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
    let from = sheet.scroll.pos.min(height - shown);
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
            column.push(Line::from(Span::styled((*section).to_owned(), theme().dim.add_modifier(Modifier::BOLD))));
            under = section;
        }
        column.extend(lines.iter().cloned());
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::screen;

    #[test]
    fn every_key_and_what_it_does_is_reached_by_scrolling_a_narrow_window() {
        let area = Rect::new(0, 0, 40, 16);
        let mut sheet = HelpSheet::default();
        let mut seen = String::new();
        loop {
            seen.push_str(&screen(area, |buf| help(buf, area, &sheet, true)).join("\n"));
            if sheet.scroll.pos >= sheet.scroll.max.get() {
                break;
            }
            sheet.scroll.pos += 1;
        }
        let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let seen: std::collections::HashSet<_> = words(&seen).into_iter().collect();
        for (_, key, does) in HELP {
            for word in words(key).into_iter().chain(words(does)) {
                assert!(seen.contains(&word), "{key}: {word}");
            }
        }
    }
}
