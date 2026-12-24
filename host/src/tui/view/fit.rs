//! In tests, drawing a text that doesn't keep to its place is a problem: one written over another, run into it, or a
//! sentence of this app's own that is cut short (only what someone or something named may end in "…"). Every test that
//! draws a screen checks it, and `story.rs` draws them all on long names in narrow windows.

use std::cell::RefCell;

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;

use super::super::l10n;

thread_local! {
    /// The problems found so far, for a test that gathers them; `None`: the first one stops the test.
    static FOUND: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// What `draw` drew that doesn't fit.
pub(in crate::tui) fn problems(draw: impl FnOnce()) -> Vec<String> {
    FOUND.set(Some(vec![]));
    draw();
    FOUND.take().unwrap_or_default()
}

fn tell(problem: &str) {
    let gathered = FOUND.with_borrow_mut(|f| f.as_mut().map(|f| f.push(problem.to_owned())).is_some());
    assert!(gathered, "{problem}");
}

/// What a frame, a rule or a bar is drawn with: a text may stand right beside it.
fn is_drawn(symbol: &str) -> bool {
    symbol.chars().all(|c| matches!(c, '─'..='╿' | '▀'..='▟' | '▰' | '▱'))
}

fn blank(cell: &Cell) -> bool {
    cell.symbol().trim().is_empty()
}

/// The words already on row `y` around column `x`, to name them.
fn there(buf: &Buffer, x: u16, y: u16) -> String {
    let row = |x: u16| buf[(x, y)].symbol();
    let gap = |x: u16| blank(&buf[(x, y)]) && (x + 1 >= buf.area.right() || blank(&buf[(x + 1, y)]));
    let from = (buf.area.left()..=x).rev().take_while(|&x| !gap(x)).last().unwrap_or(x);
    (from..buf.area.right()).take_while(|&x| !gap(x)).map(row).collect()
}

/// `line` is about to be written at `x`, in `room` cells.
#[expect(clippy::disallowed_methods, reason = "draws what put_line is about to, to compare")]
pub(super) fn check(buf: &Buffer, x: u16, y: u16, room: u16, line: &Line<'_>) {
    let area = Rect::new(x, y, room, 1);
    let mut new = Buffer::empty(area);
    let cut = line.width() > usize::from(room);
    let (end, _) = new.set_line(x, y, line, if cut { room - 1 } else { room });
    let end = if cut { new.set_stringn(end, y, "…", 1, Style::default()).0 } else { end };
    let words: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    // A rule may carry its title.
    let taken = |x: u16| {
        !blank(&buf[(x, y)]) && !matches!(buf[(x, y)].symbol(), "─") && buf[(x, y)].symbol() != new[(x, y)].symbol()
    };
    if let Some(at) = (x..end).find(|&x| taken(x)) {
        tell(&format!("\"{}\" lies over \"{}\"", words.trim(), there(buf, at, y).trim()));
        return;
    }
    // A mark at the edge of a row stands right beside its words.
    if end < buf.area.right() && end > x && !blank(&new[(end - 1, y)]) && !is_drawn(new[(end - 1, y)].symbol()) {
        let next = &buf[(end, y)];
        if !blank(next) && !is_drawn(next.symbol()) {
            tell(&format!("\"{}\" runs into \"{}\"", words.trim(), there(buf, end, y).trim()));
        }
    }
    let starts = words.chars().next().is_some_and(|c| c != ' ' && !is_drawn(&c.to_string()));
    if x > buf.area.left() && buf[(x - 1, y)].symbol() == "…" && starts {
        tell(&format!("\"{}\" ends where \"{}\" starts", there(buf, x - 1, y).trim(), words.trim()));
    }
    if cut {
        check_whole(&words);
    }
}

/// `words` are about to be cut short; a choice's stand between its arrows.
pub(super) fn check_whole(words: &str) {
    let words = words.trim();
    let choice = words.strip_prefix("‹ ").and_then(|w| w.strip_suffix(" ›"));
    if l10n::is_own(choice.unwrap_or(words)) {
        tell(&format!("\"{words}\" is this app's own, cut short"));
    }
}

/// Some of a page's `keys` are left out, which only the lowest window that is drawn (`view::draw`) may do.
pub(super) fn check_keys(buf: &Buffer, keys: &str) {
    const LOWEST: u16 = 12;
    if buf.area.height > LOWEST {
        tell(&format!("there is no room for all of the keys \"{keys}\""));
    }
}

/// `s` is about to be written from `x` to the right end of its row.
pub(super) fn check_before(buf: &Buffer, x: u16, y: u16, s: &str) {
    if x > buf.area.left()
        && y < buf.area.bottom()
        && s.chars().next().is_some_and(|c| c != ' ' && !is_drawn(&c.to_string()))
    {
        let before = &buf[(x - 1, y)];
        if !blank(before) && !is_drawn(before.symbol()) {
            tell(&format!("\"{}\" runs into \"{s}\"", there(buf, x - 1, y).trim()));
        }
    }
}
