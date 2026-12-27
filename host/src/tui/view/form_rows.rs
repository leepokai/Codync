//! The rows of a sheet's short form (a network to join, a rule to add): each value beside its label, or under it where
//! it would have too little room there.

use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::super::app::Editor;
use super::super::md::width as w;
use super::buffer::{put, put_text, u};
use super::forms::VALUE;
use super::overlay::input_line;
use super::style::theme;

/// The narrowest column of labels: forms of short ones line up too.
const LABELS: u16 = 18;

pub(super) struct FormRows {
    /// The labels' column with the free cell after it.
    label: u16,
    under: bool,
}

impl FormRows {
    /// The rows of a form with these `labels` in `width` cells.
    pub(super) fn of<'a>(labels: impl Iterator<Item = &'a str>, width: u16) -> Self {
        let label = u(labels.map(w).max().unwrap_or_default() + 1).max(LABELS);
        Self { label, under: width < label + VALUE }
    }

    /// Writes a field's `label` from row `y` of `body` on, bold while the field is in use; `y` goes to the row after
    /// the field. Returns where its value goes.
    pub(super) fn label(&self, buf: &mut Buffer, body: Rect, y: &mut u16, label: &str, in_use: bool) -> Rect {
        let t = theme();
        let style = if in_use { t.bold } else { t.secondary }.patch(t.panel);
        let x = if self.under {
            *y = put_text(buf, Rect { y: *y, height: body.bottom().saturating_sub(*y), ..body }, label, style);
            2
        } else {
            put(buf, body.x, *y, self.label - 1, label, style);
            self.label
        };
        *y += 1;
        Rect::new(body.x + x, *y - 1, body.width.saturating_sub(x), 1)
    }
}

/// The one field of a sheet, being typed in. Returns its row.
pub(super) fn only_field(buf: &mut Buffer, body: Rect, y: &mut u16, typed: &Editor, hint: &str) -> Range<u16> {
    input_line(buf, Rect::new(body.x, *y, body.width, 1), *y, typed, hint, true, false);
    *y += 1;
    *y - 1..*y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::screen;

    /// A form of one field with its value written, in `width` cells.
    fn drawn(label: &str, width: u16) -> Vec<String> {
        let area = Rect::new(0, 0, width, 3);
        let lines = screen(area, |buf| {
            let mut y = 0;
            let value = FormRows::of([label].into_iter(), width).label(buf, area, &mut y, label, true);
            put(buf, value.x, value.y, value.width, "‹ Any computer ›", theme().text);
        });
        lines.iter().map(|line| line.trim_end().to_owned()).collect()
    }

    #[test]
    fn a_value_stands_beside_its_label_or_under_it_where_it_has_no_room_there() {
        assert_eq!(drawn("From computer", 60), ["From computer     ‹ Any computer ›", "", ""]);
        assert_eq!(drawn("From computer", 34), ["From computer", "  ‹ Any computer ›", ""]);
        assert_eq!(drawn("A label longer than its row is wide", 34)[..2], ["A label longer than its row is", "wide"]);
    }
}
