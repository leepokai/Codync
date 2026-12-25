//! A task's details: what it was handed out with, and what was said about it since, each with who and when.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::super::app::App;
use super::super::l10n::{keys, tr};
use super::super::manage::{Said, TaskWordsSheet, WordsFetched};
use super::super::md;
use super::buffer::{centered, frame_box, put_line, u};
use super::foot::ruled_foot;
use super::style::theme;
use super::time::when;

pub(super) fn task_words(buf: &mut Buffer, area: Rect, app: &App, p: &TaskWordsSheet) {
    let t = theme();
    let r = centered(area, 96, area.height.saturating_sub(4));
    let inner = frame_box(buf, r, t.text, t.panel, Some((&p.title, t.text)));
    let body = ruled_foot(buf, inner, None, "↑↓ scroll · esc back");
    let width = usize::from(body.width);
    let bot = app.bots.get(&p.bot).map_or("", |b| b.name.as_str());
    let lines = match &p.fetched {
        WordsFetched::Loading => vec![Line::from(Span::styled(format!(" {}", tr("Loading…")), t.dim))],
        WordsFetched::Failed(e) => {
            let failed = Span::styled(format!("{} · {}", tr(e), keys("r try again")), t.red);
            md::wrap(&[failed], width, &[Span::raw(" ")], &[Span::raw(" ")])
        }
        WordsFetched::Loaded { brief, later } => words(brief, later, bot, width),
    };
    let h = usize::from(body.height);
    let max = lines.len().saturating_sub(h);
    p.scroll.max.set(max);
    p.scroll.page.set(h);
    for (i, l) in lines.iter().skip(p.scroll.at()).take(h).enumerate() {
        put_line(buf, body.x, body.y + u(i), body.width, l);
    }
}

/// The two sections in `width` cells: the brief, then what was added, where something was.
fn words(brief: &Said, later: &[Said], bot: &str, width: usize) -> Vec<Line<'static>> {
    let heading = |text| Line::from(Span::styled(format!(" {}", tr(text)), theme().bold));
    let mut lines = vec![heading("Brief")];
    said(&mut lines, brief, bot, width);
    if !later.is_empty() {
        lines.extend([Line::default(), heading("Added later")]);
    }
    for (at, one) in later.iter().enumerate() {
        if at > 0 {
            lines.push(Line::default());
        }
        said(&mut lines, one, bot, width);
    }
    lines
}

/// Who said it and when, over the words as they were written.
fn said(lines: &mut Vec<Line<'static>>, one: &Said, bot: &str, width: usize) {
    let (t, pad) = (theme(), [Span::raw(" ")]);
    let line = [one.who(bot), when(one.at)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>();
    lines.extend(md::wrap(&[Span::styled(line.join(" · "), t.dim)], width, &pad, &pad));
    for text in one.text.lines() {
        lines.extend(md::wrap(&[Span::styled(text.to_owned(), t.text)], width, &pad, &pad));
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::manage::Who;
    use super::*;

    #[test]
    fn the_brief_comes_first_then_what_was_added_each_under_who_said_it() {
        let one = |by, text: &str| Said { by, at: 0, text: text.to_owned() };
        let text = |later: &[Said]| {
            let lines = words(&one(Who::Bot, "Write them.\nAll."), later, "Ada", 40);
            lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>()
        };
        assert_eq!(text(&[]), [" Brief", " Ada", " Write them.", " All."], "nothing added: no heading for it");
        let later = [one(Who::User, "short"), one(Who::App("Linear".into()), "the API too")];
        let shown = text(&later)[4..].join("|");
        assert_eq!(shown, "| Added later| You| short|| Linear| the API too");
    }
}
