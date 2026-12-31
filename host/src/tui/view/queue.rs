//! The band over the composer: the user's messages waiting for their turn, and the keys that act on them.

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use super::super::app::{App, Bot, Entry};
use super::super::l10n::{self, fill, tr};
use super::super::md::width as w;
use super::buffer::{put, rput, u};
use super::foot::key_lines;
use super::style::theme;

/// Draws `bot`'s waiting messages over the composer, down to `bottom` (the composer, or the background line over
/// it): where the band starts.
pub(super) fn queue_band(buf: &mut Buffer, r: Rect, app: &App, bot: &Bot, bottom: u16, typing: bool) -> u16 {
    let t = theme();
    let keys = match (app.queue_keys(), typing) {
        (false, _) => QueueKeys::Hidden,
        (true, false) => QueueKeys::Ready,
        (true, true) => QueueKeys::AfterEsc,
    };
    let rows = queued_rows(&app.queued(&bot.id), keys, app.recalls(&bot.id).then_some("Y edit"));
    draw_queued(buf, Rect::new(r.x + 1, r.y, r.width - 2, bottom.saturating_sub(r.y)), &rows, t.text)
}

/// Draws the queue's `rows` at the bottom of `r`: a message's keys beside it, or under it where they would leave it
/// fewer than [`WORDS`] cells. Returns the row they start at.
pub(super) fn draw_queued(buf: &mut Buffer, r: Rect, rows: &[(String, String)], base: Style) -> u16 {
    let t = theme();
    let lines: Vec<(&str, String)> = rows
        .iter()
        .flat_map(|(text, keys)| {
            if keys.is_empty() || w(keys) + WORDS < usize::from(r.width) {
                return vec![(text.as_str(), keys.clone())];
            }
            let under = key_lines(keys, r.width).into_iter().map(|keys| ("", keys));
            std::iter::once((text.as_str(), String::new())).chain(under).collect()
        })
        .collect();
    let top = r.bottom().saturating_sub(u(lines.len())).max(r.y);
    for (y, (text, keys)) in (top..r.bottom()).zip(&lines) {
        let end = rput(buf, r.x, r.right(), y, keys, base.patch(t.dim));
        put(buf, r.x, y, end.saturating_sub(r.x + 1), text, base.patch(t.secondary));
    }
    top
}

/// The fewest cells a waiting message is worth reading in.
const WORDS: usize = 12;

/// Which keys the queue band names.
#[derive(Clone, Copy)]
pub(super) enum QueueKeys {
    /// A host too old for them.
    Hidden,
    Ready,
    /// Typing: they wait for esc.
    AfterEsc,
}

/// The queue band's rows, (text, keys): up to three messages, oldest first (more are counted), `S` beside the first
/// (it goes next) and `D` beside the last, with the key that brings it back to edit (`edit`) on a host that does.
pub(super) fn queued_rows(queued: &[&Entry], keys: QueueKeys, edit: Option<&str>) -> Vec<(String, String)> {
    let label = |e: &Entry| {
        let text = super::roster::plain(e.text().lines().next().unwrap_or_default());
        let files: Vec<String> = e.attachments().iter().map(|(name, _)| format!("▤ {name}")).collect();
        format!("› {}", if text.is_empty() { files.join("  ") } else { text })
    };
    let row = |e: &&Entry| (label(e), e.delivery().unwrap_or_default());
    let mut rows: Vec<(String, String)> = if queued.len() > 3 {
        let mut rows: Vec<_> = queued[..2].iter().map(row).collect();
        let more = fill(&tr("+ {count} more"), &[("count", &(queued.len() - 2).to_string())]);
        rows.push((format!("  {more}"), String::new()));
        rows
    } else {
        queued.iter().map(row).collect()
    };
    // One that waits for another computer says so before the keys; else the band's label leads the first.
    let hint = |own: &str, first: bool, said: Vec<&str>| {
        let mut parts: Vec<Cow<str>> = match (own, first) {
            ("", true) => vec![tr("queued")],
            ("", false) => vec![],
            _ => vec![own.to_owned().into()],
        };
        if said.is_empty() {
            return parts.join(" · ");
        }
        if matches!(keys, QueueKeys::AfterEsc) {
            parts.push("esc".into());
        }
        if !matches!(keys, QueueKeys::Hidden) {
            parts.push(l10n::keys(&said.join(" · ")).into());
        }
        parts.join(" · ")
    };
    // What waits for another computer can't go sooner.
    let sends = queued.first().is_some_and(|e| !e.undelivered()).then_some("S send now");
    let takes_back = || std::iter::once("D remove").chain(edit);
    match rows.as_mut_slice() {
        [] => {}
        [only] => only.1 = hint(&only.1, true, sends.into_iter().chain(takes_back()).collect()),
        [first, .., last] => {
            first.1 = hint(&first.1, true, sends.into_iter().collect());
            last.1 = hint(&last.1, false, takes_back().collect());
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_queue_band_shows_the_oldest_first_with_the_keys_beside_who_they_act_on() {
        use crate::tui::app::Kind;
        let entry = |id: &str, data: serde_json::Value| Entry {
            id: id.into(),
            seq: 0,
            turn: 0,
            kind: Kind::User,
            data,
            created_at: 0,
        };
        let one = entry("1", serde_json::json!({"text": "first\nmore", "status": "queued"}));
        let file = entry("2", serde_json::json!({"attachments": [{"name": "a.png", "size": 1}], "status": "queued"}));
        assert_eq!(queued_rows(&[], QueueKeys::Ready, None), Vec::<(String, String)>::new());
        assert_eq!(
            queued_rows(&[&one], QueueKeys::Ready, Some("Y edit")),
            [("› first".to_owned(), "queued · S send now · D remove · Y edit".to_owned())]
        );
        assert_eq!(
            queued_rows(&[&one, &file], QueueKeys::AfterEsc, None),
            [
                ("› first".to_owned(), "queued · esc · S send now".to_owned()),
                ("› ▤ a.png".to_owned(), "esc · D remove".to_owned())
            ]
        );
        let rows = queued_rows(&[&one, &one, &one, &file], QueueKeys::Ready, None);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2], ("  + 2 more".to_owned(), "D remove".to_owned()));
        // An older host takes neither key: the band only says what waits.
        let rows = queued_rows(&[&one, &file], QueueKeys::Hidden, Some("Y edit"));
        assert_eq!((rows[0].1.as_str(), rows[1].1.as_str()), ("queued", ""));
    }
}
