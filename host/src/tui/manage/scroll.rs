//! The scroll of a sheet's page: one that only shows text (a memory note, What's new), one with rows to pick from, a form.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};

use super::ctrl;

/// A page's scroll, by wrapped row; the last draw sets the row it opens at, how far it goes and a page's height.
#[derive(Default)]
pub struct Scroll {
    /// The first row shown, once a key moved it.
    pub top: Option<usize>,
    /// The first row shown before that: as far down as the picked row needs.
    pub start: Cell<usize>,
    pub max: Cell<usize>,
    pub page: Cell<usize>,
}

impl Scroll {
    /// The first row shown. A refresh or a resize can leave the one a key moved it to past the end.
    pub(in crate::tui) fn at(&self) -> usize {
        self.top.unwrap_or(self.start.get()).min(self.max.get())
    }

    /// ↑↓, PageUp/PageDown and Ctrl-d/u; false for a key it doesn't take.
    pub(in crate::tui) fn key(&mut self, k: KeyEvent) -> bool {
        let (at, max) = (self.at(), self.max.get());
        let half = (self.page.get() / 2).max(1);
        self.top = Some(match k.code {
            KeyCode::Down | KeyCode::Char('j') => (at + 1).min(max),
            KeyCode::Up | KeyCode::Char('k') => at.saturating_sub(1),
            KeyCode::PageDown => (at + half).min(max),
            KeyCode::PageUp => at.saturating_sub(half),
            KeyCode::Char('d') if ctrl(k) => (at + half).min(max),
            KeyCode::Char('u') if ctrl(k) => at.saturating_sub(half),
            _ => return false,
        });
        true
    }

    /// The same keys on a page with `rows` to pick from: ↑↓ go over those, and through what the page says over the first
    /// and under the last.
    pub(in crate::tui) fn rows_key(&mut self, cursor: &mut usize, rows: usize, k: KeyEvent) -> bool {
        let (at, start) = (self.at(), self.start.get());
        match k.code {
            KeyCode::Down | KeyCode::Char('j') if at >= start && *cursor + 1 < rows => *cursor += 1,
            KeyCode::Up | KeyCode::Char('k') if at <= start && *cursor > 0 => *cursor -= 1,
            _ => return self.key(k),
        }
        self.top = None;
        true
    }

    /// The keys of a page with something to type or to choose: PageUp/PageDown read on in it, and any other key goes back
    /// to the field it is for.
    pub(in crate::tui) fn form_key(&mut self, k: KeyEvent) -> bool {
        if matches!(k.code, KeyCode::PageUp | KeyCode::PageDown) {
            return self.key(k);
        }
        self.top = None;
        false
    }
}

/// The same keys on a conversation read from its end, `lines` up from the bottom: `max` and `page` are what the last
/// draw found.
pub(super) fn up_from_end(lines: &mut usize, max: usize, page: usize, k: KeyEvent) {
    let half = (page / 2).max(1);
    *lines = match k.code {
        KeyCode::Up | KeyCode::Char('k') => (*lines + 1).min(max),
        KeyCode::Down | KeyCode::Char('j') => lines.saturating_sub(1),
        KeyCode::PageUp => (*lines + half).min(max),
        KeyCode::PageDown => lines.saturating_sub(half),
        KeyCode::Char('u') if ctrl(k) => (*lines + half).min(max),
        KeyCode::Char('d') if ctrl(k) => lines.saturating_sub(half),
        _ => *lines,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_stops_at_the_end_the_draw_set() {
        let key = |code| KeyEvent::from(code);
        let mut scroll = Scroll { top: Some(10), ..Scroll::default() };
        scroll.max.set(30);
        scroll.page.set(20);
        assert!(scroll.key(key(KeyCode::PageDown)));
        assert_eq!(scroll.at(), 20);
        assert!(scroll.key(key(KeyCode::PageDown)));
        assert_eq!(scroll.at(), 30, "no further than the last wrapped row");
        scroll.max.set(5);
        assert!(scroll.key(key(KeyCode::Up)));
        assert_eq!(scroll.at(), 4, "a shorter text: the first ↑ moves from its end");
        assert!(!scroll.key(key(KeyCode::Enter)));
    }

    #[test]
    fn the_arrows_go_over_the_rows_then_through_the_rest_of_the_page_and_back() {
        let (mut scroll, mut cursor) = (Scroll::default(), 0);
        scroll.max.set(2);
        let mut press = |code| {
            assert!(scroll.rows_key(&mut cursor, 2, KeyEvent::from(code)));
            (cursor, scroll.at())
        };
        assert_eq!([(); 4].map(|()| press(KeyCode::Down)), [(1, 0), (1, 1), (1, 2), (1, 2)]);
        assert_eq!([(); 4].map(|()| press(KeyCode::Up)), [(1, 1), (1, 0), (0, 0), (0, 0)]);
    }

    #[test]
    fn what_a_low_window_hides_over_the_first_row_is_read_with_the_same_keys() {
        let (mut scroll, mut cursor) = (Scroll::default(), 0);
        scroll.max.set(9);
        scroll.page.set(4);
        scroll.start.set(2);
        let mut press = |code| {
            assert!(scroll.rows_key(&mut cursor, 2, KeyEvent::from(code)));
            (cursor, scroll.at())
        };
        assert_eq!([(); 3].map(|()| press(KeyCode::Up)), [(0, 1), (0, 0), (0, 0)]);
        assert_eq!([(); 3].map(|()| press(KeyCode::Down)), [(0, 1), (0, 2), (1, 2)], "back down, then the next row");
        assert_eq!([KeyCode::PageUp, KeyCode::PageDown].map(&mut press), [(1, 0), (1, 2)]);
    }

    #[test]
    fn a_form_reads_on_by_the_page_and_typing_goes_back_to_the_field() {
        let mut scroll = Scroll::default();
        scroll.max.set(9);
        scroll.page.set(6);
        assert!(scroll.form_key(KeyCode::PageDown.into()));
        assert_eq!(scroll.at(), 3);
        assert!(!scroll.form_key(KeyCode::Char('j').into()), "a letter is typed");
        assert_eq!(scroll.at(), 0);
    }
}
