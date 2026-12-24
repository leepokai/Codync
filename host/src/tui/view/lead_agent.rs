//! The lead badge's role explanation, also available with I on the lead bot.
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Span;

use super::super::{l10n::tr, manage::Scroll, md};
use super::buffer::{centered, frame_box, scroll_lines};
use super::foot::keys_foot;
use super::style::theme;

const DESCRIPTION: &str = "Your lead agent is your first point of contact. It follows your goals and unfinished tasks, suggests useful next steps, and coordinates work with your other bots. The lead Codync sets up has a Check in routine that runs twice a day by default; you can change or pause it in Routines.";

pub(super) fn lead_agent(buf: &mut Buffer, area: Rect, scroll: &Scroll) {
    let t = theme();
    let r = centered(area, 62, 16);
    let inner = frame_box(buf, r, t.amber, t.panel, Some((tr("Lead agent").as_ref(), t.amber)));
    let body = keys_foot(buf, inner, None, "↑↓ scroll · esc close");
    let lines = md::wrap(&[Span::styled(tr(DESCRIPTION).into_owned(), t.text)], usize::from(body.width), &[], &[]);
    scroll_lines(buf, body, &lines, scroll);
}
