//! The scroll of a sheet's page: one that only shows text (a memory note, What's new), one with rows to pick from, a form.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};

use super::ctrl;

/// A read-only text's scroll, by wrapped row; the last draw sets how far it goes and a page's height.
#[derive(Default)]
pub struct Scroll {
    pub pos: usize,
    pub max: Cell<usize>,
    pub page: Cell<usize>,
}

impl Scroll {
    /// ↑↓, PageUp/PageDown and Ctrl-d/u; false for a key it doesn't take.
    pub(in crate::tui) fn key(&mut self, k: KeyEvent) -> bool {
        let max = self.max.get();
        let half = (self.page.get() / 2).max(1);
        // A refresh or a resize can leave the position past the end.
        let pos = self.pos.min(max);
        self.pos = match k.code {
            KeyCode::Down | KeyCode::Char('j') => (pos + 1).min(max),
            KeyCode::Up | KeyCode::Char('k') => pos.saturating_sub(1),
            KeyCode::PageDown => (pos + half).min(max),
            KeyCode::PageUp => pos.saturating_sub(half),
            KeyCode::Char('d') if ctrl(k) => (pos + half).min(max),
            KeyCode::Char('u') if ctrl(k) => pos.saturating_sub(half),
            _ => return false,
        };
        true
    }

    /// The same keys on a page with `rows` to pick from: ↑↓ go over those first, then on through the rest of the page.
    pub(in crate::tui) fn rows_key(&mut self, cursor: &mut usize, rows: usize, k: KeyEvent) -> bool {
        match k.code {
            KeyCode::Down | KeyCode::Char('j') if *cursor + 1 < rows => {
                *cursor += 1;
                self.pos = 0;
            }
            KeyCode::Up | KeyCode::Char('k') if self.pos == 0 => *cursor = cursor.saturating_sub(1),
            _ => return self.key(k),
        }
        true
    }

    /// The keys of a page with something to type or to choose: PageUp/PageDown read on in it, and any other key goes back
    /// to the field it is for.
    pub(in crate::tui) fn form_key(&mut self, k: KeyEvent) -> bool {
        if matches!(k.code, KeyCode::PageUp | KeyCode::PageDown) {
            return self.key(k);
        }
        self.pos = 0;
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
        let mut scroll = Scroll { pos: 10, ..Scroll::default() };
        scroll.max.set(30);
        scroll.page.set(20);
        assert!(scroll.key(key(KeyCode::PageDown)));
        assert_eq!(scroll.pos, 20);
        assert!(scroll.key(key(KeyCode::PageDown)));
        assert_eq!(scroll.pos, 30, "no further than the last wrapped row");
        scroll.max.set(5);
        assert!(scroll.key(key(KeyCode::Up)));
        assert_eq!(scroll.pos, 4, "a shorter text: the first ↑ moves from its end");
        assert!(!scroll.key(key(KeyCode::Enter)));
    }

    #[test]
    fn the_arrows_go_over_the_rows_then_through_the_rest_of_the_page_and_back() {
        let (mut scroll, mut cursor) = (Scroll::default(), 0);
        scroll.max.set(2);
        let mut press = |code| {
            assert!(scroll.rows_key(&mut cursor, 2, KeyEvent::from(code)));
            (cursor, scroll.pos)
        };
        assert_eq!([(); 4].map(|()| press(KeyCode::Down)), [(1, 0), (1, 1), (1, 2), (1, 2)]);
        assert_eq!([(); 4].map(|()| press(KeyCode::Up)), [(1, 1), (1, 0), (0, 0), (0, 0)]);
    }

    #[test]
    fn a_form_reads_on_by_the_page_and_typing_goes_back_to_the_field() {
        let mut scroll = Scroll::default();
        scroll.max.set(9);
        scroll.page.set(6);
        assert!(scroll.form_key(KeyCode::PageDown.into()));
        assert_eq!(scroll.pos, 3);
        assert!(!scroll.form_key(KeyCode::Char('j').into()), "a letter is typed");
        assert_eq!(scroll.pos, 0);
    }
}
