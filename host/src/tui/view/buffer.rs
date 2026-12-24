//! Buffer helpers: text, lines, boxes, fills and scrolled sheets.

use std::borrow::Cow;
use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::super::manage::Scroll;
use super::super::md::{truncate, width as w, wrap};
use super::foot::ruled_foot;
use super::style::theme;
use super::{set_cursor, take_cursor};

/// Writes the first line of `s` at `x` in at most `max` cells; one that is longer ends in `…`. Returns the column after
/// it. Callers translate interface labels. Names, drafts and message previews stay as written.
pub(in crate::tui) fn put(buf: &mut Buffer, x: u16, y: u16, max: u16, s: &str, style: Style) -> u16 {
    put_line(buf, x, y, max, &Line::from(Span::styled(s.lines().next().unwrap_or_default(), style)))
}

/// Writes a line of several styles as [`put`] does one of a single style.
#[expect(clippy::disallowed_methods, reason = "every text of the terminal is written here")]
pub(in crate::tui) fn put_line(buf: &mut Buffer, x: u16, y: u16, max: u16, line: &Line<'_>) -> u16 {
    let room = max.min(buf.area.right().saturating_sub(x));
    if room == 0 || y >= buf.area.bottom() {
        return x;
    }
    #[cfg(test)]
    super::fit::check(buf, x, y, room, line);
    if line.width() <= usize::from(room) {
        return buf.set_line(x, y, line, room).0;
    }
    // A lone "…" says nothing.
    if room == 1 {
        return x;
    }
    let (end, _) = buf.set_line(x, y, line, room - 1);
    let last = if end > x {
        buf[(end - 1, y)].style()
    } else {
        line.spans.first().map_or(line.style, |s| line.style.patch(s.style))
    };
    buf.set_stringn(end, y, "…", 1, last).0
}

/// Writes `s` to end at `right`, in the cells from `left` on: a longer one ends in `…`, and one with room for a word at
/// most isn't written. Returns where it starts, which is where the words before it have to end.
pub(in crate::tui) fn rput(buf: &mut Buffer, left: u16, right: u16, y: u16, s: &str, style: Style) -> u16 {
    let (width, room) = (u(w(s)), right.saturating_sub(left));
    if width > room && room < WORD {
        return right;
    }
    let x = right - width.min(room);
    #[cfg(test)]
    super::fit::check_before(buf, x, y, s);
    put(buf, x, y, room, s, style);
    x
}

/// Fewer cells than this say nothing of a text that needs more.
const WORD: u16 = 4;

/// `s` over lines of `width` cells, breaking between words; where it needs more than `most`, the last ends in `…`.
pub(in crate::tui) fn text_lines(s: &str, width: u16, most: usize) -> Vec<String> {
    let mut lines: Vec<String> =
        wrap(&[Span::raw(s.to_owned())], usize::from(width), &[], &[]).iter().map(Line::to_string).collect();
    if lines.len() > most.max(1) {
        #[cfg(test)]
        super::fit::check_whole(s);
        let rest = lines.split_off(most.max(1) - 1).join(" ");
        lines.push(truncate(&rest, usize::from(width)));
    }
    lines
}

/// Writes `s` whole from the top of `r`, over as many of its rows as it takes; returns the row after it.
pub(in crate::tui) fn put_text(buf: &mut Buffer, r: Rect, s: &str, style: Style) -> u16 {
    let lines = wrap(&[Span::styled(s.to_owned(), style)], usize::from(r.width), &[], &[]);
    #[cfg(test)]
    if lines.len() > usize::from(r.height) {
        super::fit::check_whole(s);
    }
    put_lines(buf, r, &lines)
}

/// Writes `lines` from the top of `r`; where there are more than it has rows, the last one goes on into `…`. Returns the
/// row after them.
pub(in crate::tui) fn put_lines(buf: &mut Buffer, r: Rect, lines: &[Line<'static>]) -> u16 {
    let shown = usize::from(r.height).min(lines.len());
    for (i, (y, line)) in (r.top()..r.bottom()).zip(lines).enumerate() {
        if i + 1 == shown && shown < lines.len() {
            let rest = lines[i..].iter().flat_map(|l| l.spans.iter().cloned().chain([Span::raw(" ")]));
            put_line(buf, r.x, y, r.width, &Line::from(rest.collect::<Vec<_>>()));
        } else {
            put_line(buf, r.x, y, r.width, line);
        }
    }
    r.y + u(shown)
}

/// `items` from row `y` on, each whole beside its mark, over the lines it takes. Returns the rows of the one `at`.
pub(in crate::tui) fn entries(
    buf: &mut Buffer,
    body: Rect,
    y: &mut u16,
    items: impl Iterator<Item = (String, String)>,
    at: usize,
) -> Range<u16> {
    let t = theme();
    let mut picked = body.y..*y;
    for (i, (mark, text)) in items.enumerate() {
        let x = body.x + u(w(&mark));
        let lines = text_lines(&text, body.right().saturating_sub(x), usize::MAX);
        let rows = *y..*y + u(lines.len());
        let base = if i == at { t.sel } else { t.panel };
        if i == at {
            restyle(buf, Rect::new(body.x - 1, *y, body.width + 2, u(lines.len())), base);
            picked = rows.clone();
        }
        put(buf, body.x, *y, x - body.x, &mark, t.text.patch(base));
        for (y, line) in rows.clone().zip(&lines) {
            put(buf, x, y, body.right().saturating_sub(x), line, t.text.patch(base));
        }
        *y = rows.end;
    }
    picked
}

/// Writes `items`, `gap` cells apart, on `r`'s first row: as many as fit whole, the one at `current` always among them
/// (cut where it has no room alone), with `…` where there are more. Returns where each of them is, and the column the
/// next one would start at.
pub(in crate::tui) fn side_by_side(
    buf: &mut Buffer,
    r: Rect,
    gap: u16,
    items: &[(String, Style)],
    current: usize,
) -> (Vec<(usize, Rect)>, u16) {
    if items.is_empty() {
        return (vec![], r.x);
    }
    let (current, more) = (current.min(items.len() - 1), gap + 1);
    // The cells the items `from..to` take, with the marks of those left out on either side.
    let taken = |from: usize, to: usize| {
        let marks = usize::from(from > 0) + usize::from(to < items.len());
        items[from..to].iter().map(|(item, _)| w(item) + usize::from(gap)).sum::<usize>() - usize::from(gap)
            + marks * usize::from(more)
    };
    let room = usize::from(r.width);
    let first = (0..current).find(|&from| taken(from, current + 1) <= room).unwrap_or(current);
    let last = (current + 1..=items.len()).rev().find(|&to| taken(first, to) <= room).unwrap_or(current + 1);
    let right = r.right().saturating_sub(if last < items.len() { more } else { 0 });
    let (mut x, mut shown) = (r.x, vec![]);
    if first > 0 {
        x = put(buf, x, r.y, 1, "…", theme().dim) + gap;
    }
    for (i, (item, style)) in items.iter().enumerate().take(last).skip(first) {
        let end = put(buf, x, r.y, right.saturating_sub(x), item, *style);
        shown.push((i, Rect::new(x, r.y, end - x, 1)));
        x = end + gap;
    }
    if last < items.len() {
        x = put(buf, x, r.y, 1, "…", theme().dim) + gap;
    }
    (shown, x)
}

/// [`side_by_side`] for labels that bring their own space.
pub(in crate::tui) fn tabs(
    buf: &mut Buffer,
    r: Rect,
    tabs: &[(String, Style)],
    current: usize,
) -> (Vec<(usize, Rect)>, u16) {
    side_by_side(buf, r, 1, tabs, current)
}

/// Draws a form's rows, `height` of them, and shows of them what fits in `r`: the part with the text cursor, else the
/// one with row `focus`.
pub(in crate::tui) fn scrolled(
    buf: &mut Buffer,
    r: Rect,
    height: u16,
    focus: u16,
    draw: impl FnOnce(&mut Buffer, Rect),
) {
    if height <= r.height {
        return draw(buf, r);
    }
    let mut rows = sheet_rows(buf, r, height);
    draw(&mut rows, Rect { height, ..r });
    let cursor = take_cursor();
    let focus = cursor.map_or(focus, |at| at.y - r.y);
    show(buf, r, &rows, (focus + 1).saturating_sub(r.height).min(height - r.height), cursor);
}

/// Draws a page as long as it is and shows of it what fits in `r`: the rows the keys are on, or where `scroll` was moved
/// to, whose bounds it sets. `draw` returns those rows and the row after the page's last one.
pub(in crate::tui) fn paged(
    buf: &mut Buffer,
    r: Rect,
    scroll: &Scroll,
    draw: impl Fn(&mut Buffer, Rect) -> (Range<u16>, u16),
) {
    let mut height = r.height.max(100);
    let (rows, on, end) = loop {
        let mut rows = sheet_rows(buf, r, height);
        let (on, end) = draw(&mut rows, Rect { height, ..r });
        // One that filled all it got may go on.
        if end < r.y + height || height > 5_000 {
            break (rows, on, end);
        }
        height *= 4;
    };
    // The longest page drawn ends there.
    let end = end.min(r.y + height);
    // The first of the keys' rows shows, also where all of them don't fit.
    scroll.start.set(usize::from(on.end.saturating_sub(r.bottom()).min(on.start.saturating_sub(r.y))));
    scroll.max.set(usize::from((end - r.y).saturating_sub(r.height)));
    scroll.page.set(usize::from(r.height));
    show(buf, r, &rows, u(scroll.at()), take_cursor());
}

/// An empty page of `height` rows from the top of `r`, with the cell on either side a picked row's bar reaches into.
fn sheet_rows(buf: &Buffer, r: Rect, height: u16) -> Buffer {
    let area = Rect::new(r.x.saturating_sub(1), r.y, r.width + 2, r.height).intersection(buf.area);
    let mut rows = Buffer::empty(Rect { height, ..area });
    let all = rows.area;
    fill(&mut rows, all, theme().panel);
    rows
}

/// Shows in `r` the part of `rows` after its first `hidden`, and the text `cursor` in it.
fn show(buf: &mut Buffer, r: Rect, rows: &Buffer, hidden: u16, cursor: Option<Position>) {
    for (x, y) in (r.top()..r.bottom()).flat_map(|y| (rows.area.left()..rows.area.right()).map(move |x| (x, y))) {
        buf[(x, y)] = rows[(x, y + hidden)].clone();
    }
    if let Some(at) = cursor.filter(|at| (r.top() + hidden..r.bottom() + hidden).contains(&at.y)) {
        set_cursor(Position::new(at.x, at.y - hidden));
    }
}

pub(super) fn fill(buf: &mut Buffer, r: Rect, style: Style) {
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if let Some(c) = buf.cell_mut(Position::new(x, y)) {
                c.set_symbol(" ");
                c.set_style(style);
            }
        }
    }
}

pub(in crate::tui) fn restyle(buf: &mut Buffer, r: Rect, style: Style) {
    buf.set_style(r, style);
}

pub(in crate::tui) fn hline(buf: &mut Buffer, x: u16, y: u16, width: u16, style: Style) {
    put(buf, x, y, width, &"─".repeat(usize::from(width)), style);
}

pub(super) fn vline(buf: &mut Buffer, x: u16, y: u16, h: u16, style: Style) {
    for yy in y..y + h {
        put(buf, x, yy, 1, "│", style);
    }
}

pub(in crate::tui) fn frame_box(
    buf: &mut Buffer,
    r: Rect,
    border: Style,
    bg: Style,
    title: Option<(&str, Style)>,
) -> Rect {
    fill(buf, r, bg);
    if r.width < 2 || r.height < 2 {
        return r;
    }
    let inner = usize::from(r.width - 2);
    let b = border.patch(bg);
    put(buf, r.x, r.y, r.width, &format!("╭{}╮", "─".repeat(inner)), b);
    for y in r.y + 1..r.bottom() - 1 {
        put(buf, r.x, y, 1, "│", b);
        put(buf, r.right() - 1, y, 1, "│", b);
    }
    put(buf, r.x, r.bottom() - 1, r.width, &format!("╰{}╯", "─".repeat(inner)), b);
    if let Some((t, s)) = title {
        let room = r.width.saturating_sub(4);
        // A title as wide as the frame does without the cell on each side.
        let title = if w(t) + 2 > usize::from(room) { Cow::Borrowed(t) } else { format!(" {t} ").into() };
        put(buf, r.x + 2, r.y, room, &title, s.patch(bg).add_modifier(Modifier::BOLD));
    }
    Rect::new(r.x + 2, r.y + 1, r.width.saturating_sub(4), r.height.saturating_sub(2))
}

/// A sheet that only shows text: `lines` from `scroll`'s position, the scroll hint below; sets `scroll`'s bounds.
pub(super) fn scroll_sheet(buf: &mut Buffer, r: Rect, title: &str, lines: &[Line<'_>], scroll: &Scroll) {
    let t = theme();
    let inner = frame_box(buf, r, t.text, t.panel, Some((title, t.text)));
    let body = ruled_foot(buf, inner, None, "↑↓ scroll · esc close");
    scroll_lines(buf, body, lines, scroll);
}

/// The `lines` that fit in `r` from `scroll`'s position; sets its bounds.
pub(in crate::tui) fn scroll_lines(buf: &mut Buffer, r: Rect, lines: &[Line<'_>], scroll: &Scroll) {
    let h = usize::from(r.height);
    scroll.start.set(0);
    scroll.max.set(lines.len().saturating_sub(h));
    scroll.page.set(h);
    for (y, line) in (r.top()..r.bottom()).zip(lines.iter().skip(scroll.at())) {
        put_line(buf, r.x, y, r.width, line);
    }
}

pub(super) fn dim_all(buf: &mut Buffer) {
    let shade = theme().shade;
    for c in &mut buf.content {
        c.set_style(Style::default().fg(shade).bg(Color::Reset).remove_modifier(Modifier::all()));
    }
}

pub(in crate::tui) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let wd = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    Rect::new(area.x + (area.width - wd) / 2, area.y + (area.height - h) / 3, wd, h)
}

/// Rows to skip of a list that fits `h` lines, to keep `cursor` on screen.
pub(in crate::tui) fn window(cursor: usize, h: usize) -> usize {
    cursor.saturating_sub(h.saturating_sub(1))
}

pub(in crate::tui) fn u(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyCode;

    use super::super::super::app::screen;
    use super::*;

    #[test]
    fn a_page_longer_than_any_drawn_ends_where_its_drawing_does() {
        let (area, mut scroll) = (Rect::new(0, 0, 20, 4), Scroll::default());
        let read = |scroll: &Scroll| {
            screen(area, |buf| {
                paged(buf, area, scroll, |_, r| (r.y..r.y, r.y + 20_000));
            })
        };
        read(&scroll);
        scroll.top = Some(usize::MAX);
        assert_eq!(read(&scroll).len(), 4);
    }

    #[test]
    fn a_page_opens_at_its_picked_row_and_is_read_to_both_ends() {
        let area = Rect::new(0, 0, 10, 3);
        let draw = |scroll: &Scroll| {
            let lines = screen(area, |buf| {
                paged(buf, area, scroll, |buf, r| {
                    for n in 0..9 {
                        put(buf, r.x, r.y + n, r.width, &format!("row {n}"), Style::default());
                    }
                    (r.y + 5..r.y + 6, r.y + 9)
                });
            });
            lines.iter().map(|line| line.trim_end().to_owned()).collect::<Vec<_>>()
        };
        let mut scroll = Scroll::default();
        assert_eq!(draw(&scroll), ["row 3", "row 4", "row 5"]);
        let mut read = |key: KeyCode| {
            for _ in 0..9 {
                scroll.key(key.into());
                draw(&scroll);
            }
            draw(&scroll)
        };
        assert_eq!(read(KeyCode::PageUp), ["row 0", "row 1", "row 2"]);
        assert_eq!(read(KeyCode::PageDown), ["row 6", "row 7", "row 8"]);
    }
}
