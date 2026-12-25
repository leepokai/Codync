//! A skill's details sheet: its description and instructions.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::super::app::App;
use super::super::l10n::tr;
use super::super::manage::SkillSheet;
use super::super::md;
use super::buffer::{centered, frame_box, put_line, u};
use super::foot::ruled_foot;
use super::style::theme;

pub(super) fn skill(buf: &mut Buffer, area: Rect, app: &App, s: &SkillSheet) {
    let t = theme();
    let r = centered(area, 84, area.height.saturating_sub(4));
    let inner = frame_box(buf, r, t.text, t.panel, Some((&s.name, t.text)));
    let keys = if app.skill_installed(s) {
        "Installed · ↑↓ scroll · esc close"
    } else {
        "↵ install · ↑↓ scroll · esc close"
    };
    let body = ruled_foot(buf, inner, None, keys);
    let width = usize::from(body.width);
    let mut lines =
        md::wrap(&[Span::styled(s.description.clone(), t.secondary)], width, &[Span::raw(" ")], &[Span::raw(" ")]);
    lines.push(Line::default());
    match (&s.markdown, &s.error) {
        (_, Some(e)) => {
            let failed = Span::styled(tr(e).into_owned(), t.red);
            lines.extend(md::wrap(&[failed], width, &[Span::raw(" ")], &[Span::raw(" ")]));
        }
        (None, None) => lines.push(Line::from(Span::styled(format!(" {}", tr("Loading…")), t.dim))),
        (Some(m), None) if m.is_empty() => {
            lines.push(Line::from(Span::styled(format!(" {}", tr("No instructions.")), t.dim)));
        }
        (Some(m), None) => lines.extend(md::render(m, width, 1)),
    }
    let h = usize::from(body.height);
    let max = lines.len().saturating_sub(h);
    s.max_scroll.set(max);
    s.page.set(h);
    for (i, l) in lines.iter().skip(s.scroll.min(max)).take(h).enumerate() {
        put_line(buf, body.x, body.y + u(i), body.width, l);
    }
}
