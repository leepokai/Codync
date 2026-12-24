//! A sheet's last lines: its keys or its buttons, with what went wrong over them. All of it shows, on as many lines as
//! it takes: the keys are the sheet's buttons, and half an error says nothing.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use std::borrow::Cow;

use super::super::l10n;
use super::super::md::width as w;
use super::buffer::{hline, put, put_text, rput, text_lines, u};
use super::style::theme;

/// What is said over a sheet's keys, and how: an error, or what the picked row means. In the app's language already: it
/// may be a name, which stays as written.
pub(in crate::tui) type Note<'a> = Option<(Cow<'a, str>, Style)>;

/// Draws `keys` ("↵ open · esc close") on the last lines of `inner` and `note` over them. Returns the area left for the
/// sheet's rows, a free line under it.
pub(in crate::tui) fn keys_foot(buf: &mut Buffer, inner: Rect, note: Note<'_>, keys: &str) -> Rect {
    let above = draw_keys(buf, inner, &l10n::keys(keys));
    over(buf, above, note, above.height / 2)
}

/// The lines [`keys_foot`] takes in `width` cells, the free one over them too: for a sheet as tall as what it shows.
pub(in crate::tui) fn keys_height(width: u16, note: Note<'_>, keys: &str) -> u16 {
    u(key_lines(&l10n::keys(keys), width).len()) + note_height(width, note)
}

/// [`keys_foot`] with a rule over the keys: the rows may stand right on it.
pub(in crate::tui) fn ruled_foot(buf: &mut Buffer, inner: Rect, note: Note<'_>, keys: &str) -> Rect {
    let t = theme();
    let indented = Rect { x: inner.x + 1, width: inner.width.saturating_sub(1), ..inner };
    let height = draw_keys(buf, indented, &l10n::keys(keys)).height.saturating_sub(1);
    let above = Rect { height, ..inner };
    hline(buf, inner.x, above.bottom(), inner.width, t.dim.patch(t.panel));
    // In a low window the larger half: one row of a list is a list, half a question says nothing.
    let most = above.height.div_ceil(2).min(above.height.saturating_sub(1));
    if note.is_some() { over(buf, above, note, most) } else { above }
}

/// The lines [`ruled_foot`] takes in `width` cells, its rule too.
pub(in crate::tui) fn ruled_height(width: u16, note: Note<'_>, keys: &str) -> u16 {
    1 + u(key_lines(&l10n::keys(keys), width.saturating_sub(1)).len())
        + if note.is_some() { note_height(width, note) } else { 0 }
}

/// A form's two buttons and its keys, in the app's language.
struct Buttons {
    action: String,
    cancel: String,
    keys: String,
}

impl Buttons {
    fn of(action: &str, keys: &str) -> Self {
        Self { action: button(action), cancel: button("esc Cancel"), keys: l10n::keys(keys) }
    }

    /// Whether the keys have room beside the buttons in `width` cells.
    fn beside(&self, width: u16) -> bool {
        w(&self.action) + 1 + w(&self.cancel) + 2 + w(&self.keys) <= usize::from(width)
    }
}

/// A button's label in the app's language, behind its key as the apps' own buttons write it: `l10n::keys` writes it small
/// where the language does.
fn button(label: &str) -> String {
    let shown = l10n::keys(label);
    match shown.split_once(' ') {
        Some((key @ ("↵" | "esc"), does)) => format!(" {key} {} ", l10n::first_letter(does, char::to_uppercase)),
        _ => format!(" {shown} "),
    }
}

/// A form's last lines: `action`, `esc Cancel` and `keys` beside them, or under them where they have no room; `note`
/// (what went wrong, or what the field does) over it all. Returns the area left for the form's rows.
pub(in crate::tui) fn buttons_foot(buf: &mut Buffer, inner: Rect, action: &str, keys: &str, note: Note<'_>) -> Rect {
    let t = theme();
    let buttons = Buttons::of(action, keys);
    let beside = buttons.beside(inner.width);
    let above = if beside { inner } else { draw_keys(buf, inner, &buttons.keys) };
    let above = Rect { height: above.height.saturating_sub(1), ..inner };
    let y = above.bottom();
    let x = put(buf, inner.x, y, inner.width, &buttons.action, t.btn_primary) + 1;
    let cancel = t.text.patch(t.btn).add_modifier(Modifier::BOLD);
    let x = put(buf, x, y, inner.right().saturating_sub(x), &buttons.cancel, cancel);
    if beside {
        rput(buf, x + 2, inner.right(), y, &buttons.keys, t.dim.patch(t.panel));
    }
    over(buf, above, note, above.height.saturating_sub(FIELD))
}

/// The rows a form always keeps for its fields: a name and the value under it.
pub(super) const FIELD: u16 = 2;

/// Whether [`buttons_foot`] has room in `inner` for all of `note` under the `rows` of the field the keys are on: half of
/// what a field does says nothing.
pub(super) fn holds_note(inner: Rect, rows: u16, action: &str, keys: &str, note: &str) -> bool {
    let buttons = Buttons::of(action, keys);
    let under = if buttons.beside(inner.width) { 0 } else { keys_shown(inner, &buttons.keys).len() };
    text_lines(note, inner.width, usize::MAX).len() + 1 + under + usize::from(rows) <= usize::from(inner.height)
}

/// The lines [`buttons_foot`] takes in `width` cells, the free one over them too.
pub(in crate::tui) fn buttons_height(width: u16, action: &str, keys: &str, note: Note<'_>) -> u16 {
    let buttons = Buttons::of(action, keys);
    let under = if buttons.beside(width) { 0 } else { u(key_lines(&buttons.keys, width).len()) };
    1 + under + note_height(width, note)
}

/// Draws `keys`, in the app's language already, on the last lines of `inner`, a third of them at most; returns the area
/// above.
pub(super) fn draw_keys(buf: &mut Buffer, inner: Rect, keys: &str) -> Rect {
    let t = theme();
    let lines = keys_shown(inner, keys);
    #[cfg(test)]
    if lines.len() < key_lines(keys, inner.width).len() {
        super::fit::check_keys(buf, keys);
    }
    let above = Rect { height: inner.height.saturating_sub(u(lines.len())), ..inner };
    for (y, line) in (above.bottom()..inner.bottom()).zip(&lines) {
        put(buf, inner.x, y, inner.width, line, t.dim.patch(t.panel));
    }
    above
}

/// The lines of `keys` in `inner`: all of them or, where that is over a third of its rows, as many as have room there and
/// the last one, which leaves the page. A key shows whole or not at all.
fn keys_shown(inner: Rect, keys: &str) -> Vec<String> {
    let most = usize::from(inner.height / 3).max(1);
    let fits = |lines: &Vec<String>| lines.len() <= most;
    let all = key_lines(keys, inner.width);
    let Some((first, last)) = keys.rsplit_once(" · ").filter(|_| !fits(&all)) else { return all };
    let mut first: Vec<&str> = first.split(" · ").collect();
    while first.pop().is_some() {
        let some = [&first[..], &["…", last][..]].concat().join(" · ");
        let lines = key_lines(&some, inner.width);
        if fits(&lines) {
            return lines;
        }
    }
    text_lines(last, inner.width, most)
}

/// Writes `note` at the bottom of `above`, over `most` of its rows; returns what is left over a free line, which the
/// note takes first. A few rows are all rows.
fn over(buf: &mut Buffer, above: Rect, note: Note<'_>, most: u16) -> Rect {
    let Some((text, style)) = note else {
        return Rect { height: above.height - u16::from(above.height > 3), ..above };
    };
    let lines = u(text_lines(&text, above.width, usize::from(most)).len()).min(above.height);
    let left = Rect { height: above.height - lines, ..above };
    put_text(buf, Rect { y: left.bottom(), height: lines, ..above }, &text, style.patch(theme().panel));
    left
}

/// The lines `note` takes, or the free one in its place.
fn note_height(width: u16, note: Note<'_>) -> u16 {
    note.map_or(1, |(text, _)| u(text_lines(&text, width, usize::MAX).len()))
}

/// `keys` over lines of `width` cells, a key never parted from what it does.
pub(super) fn key_lines(keys: &str, width: u16) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for key in keys.split(" · ") {
        match lines.last_mut() {
            Some(line) if w(line) + 3 + w(key) <= usize::from(width) => *line = format!("{line} · {key}"),
            _ => lines.extend(text_lines(key, width, usize::MAX)),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::super::app::screen;
    use super::*;

    fn drawn(width: u16, height: u16, draw: impl FnOnce(&mut Buffer, Rect) -> Rect) -> (Vec<String>, u16) {
        let area = Rect::new(0, 0, width, height);
        let mut left = Rect::default();
        let lines = screen(area, |buf| left = draw(buf, area));
        (lines.iter().map(|l| l.trim_end().to_owned()).collect(), left.height)
    }

    #[test]
    fn keys_and_an_error_show_whole_and_the_rows_get_what_is_left() {
        let keys = "tab switch · ↵ open · esc close";
        let (lines, left) = drawn(40, 6, |buf, r| keys_foot(buf, r, None, keys));
        assert_eq!(lines[5], keys);
        assert_eq!((left, 6 - left), (4, keys_height(40, None, keys)), "a free line over the keys");
        let error = Some(("The computer didn't answer in time".into(), Style::default()));
        let (lines, left) = drawn(24, 8, |buf, r| keys_foot(buf, r, error.clone(), keys));
        assert_eq!(lines[4..], ["The computer didn't", "answer in time", "tab switch · ↵ open", "esc close"]);
        assert_eq!((left, 8 - left), (4, keys_height(24, error, keys)));
    }

    #[test]
    fn a_forms_keys_go_under_its_buttons_where_they_have_no_room_beside_them() {
        let keys = "tab next · ^s save";
        let foot = |width| drawn(width, 8, |buf, r| buttons_foot(buf, r, "↵ Save", keys, None));
        let (lines, left) = foot(60);
        assert_eq!(lines[7], format!(" ↵ Save   esc Cancel {:>39}", "tab next · ^s save"));
        assert_eq!((left, 8 - left), (6, buttons_height(60, "↵ Save", keys, None)));
        let (lines, left) = foot(34);
        assert_eq!(lines[6..], [" ↵ Save   esc Cancel", "tab next · ^s save"]);
        assert_eq!((left, 8 - left), (5, buttons_height(34, "↵ Save", keys, None)));
    }

    #[test]
    fn a_window_too_low_for_the_keys_keeps_rows_and_leaves_out_whole_keys_before_the_last() {
        let (lines, left) = drawn(12, 6, |buf, r| keys_foot(buf, r, None, "a one · b two · c three · d four"));
        assert_eq!(lines[4..], ["a one · …", "d four"]);
        assert_eq!(left, 3);
    }
}
