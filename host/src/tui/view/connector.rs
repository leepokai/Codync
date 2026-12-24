//! An installed connector's page: Connection, Setup, Tools and its last error, scrolled as one list of lines.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::Value;

use super::super::l10n::tr;
use super::super::manage::{Connection, ConnectorPage, connection, last_error, reconnect, setup_rows, tools_title};
use super::super::md::wrap;
use super::buffer::{centered, frame_box, hline, put_keys, put_line};
use super::style::theme;

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

pub(super) fn connector(buf: &mut Buffer, area: Rect, p: &ConnectorPage) {
    let t = theme();
    let r = centered(area, 84, area.height.saturating_sub(4));
    let c = &p.page;
    let inner = frame_box(buf, r, t.text, t.panel, Some((s(c, "name"), t.text)));
    if inner.height < 5 {
        return;
    }
    let width = usize::from(inner.width);
    let mut lines: Vec<Line> = vec![];
    let text = |lines: &mut Vec<Line>, body: &str, style: Style| {
        if !body.is_empty() {
            lines.extend(wrap(&[Span::styled(body.to_owned(), style)], width, &[Span::raw(" ")], &[Span::raw(" ")]));
        }
    };
    text(&mut lines, s(c, "description"), t.secondary);

    let state = connection(c, p.loading);
    let (title, detail) = state.lines();
    heading(&mut lines, &tr("Connection"));
    let title_style = match state {
        Connection::Connected => t.green,
        Connection::Checking => t.dim,
        Connection::NeedsReconnect(_) | Connection::Problem(_) => t.red,
    };
    text(&mut lines, &title, title_style);
    text(&mut lines, &detail, t.secondary);

    heading(&mut lines, &tr("Setup"));
    for (label, value) in setup_rows(c) {
        lines.push(Line::from(vec![Span::styled(format!(" {label}: "), t.dim), Span::styled(value, t.text)]));
    }

    heading(&mut lines, &tools_title(c));
    let tools = c["tools"].as_array().map(Vec::as_slice).unwrap_or_default();
    if p.loading {
        text(&mut lines, &tr("Checking tools…"), t.dim);
    } else if tools.is_empty() {
        text(&mut lines, &tr("No tools listed."), t.dim);
    }
    for tool in tools {
        let description = s(tool, "description").replace('\n', " ");
        let mut spans = vec![Span::styled(s(tool, "name").to_owned(), t.bold)];
        if !description.is_empty() {
            spans.push(Span::styled(format!(" · {description}"), t.secondary));
        }
        lines.extend(wrap(&spans, width, &[Span::raw(" ")], &[Span::raw("   ")]));
    }

    if let Some(error) = last_error(c) {
        heading(&mut lines, &tr("Last error"));
        text(&mut lines, &tr(error), t.red);
    }

    let body = Rect::new(inner.x, inner.y, inner.width, inner.height - 2);
    let h = usize::from(body.height);
    let max = lines.len().saturating_sub(h);
    p.max_scroll.set(max);
    for (y, l) in (body.y..).zip(lines.iter().skip(p.scroll.min(max)).take(h)) {
        put_line(buf, body.x, y, body.width, l);
    }
    hline(buf, inner.x, inner.bottom() - 2, inner.width, t.dim.patch(t.panel));
    put_keys(buf, inner.x + 1, inner.bottom() - 1, inner.width - 1, &keys(c), t.dim.patch(t.panel));
}

/// A section's title, after a blank line.
fn heading(lines: &mut Vec<Line<'static>>, title: &str) {
    let t = theme();
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(format!(" {title}"), t.bold)));
}

/// The page's keys: Reconnect when it needs one, sign-in when it can swap its token for one.
fn keys(c: &Value) -> String {
    let first =
        if reconnect(c).is_some() { Some("r reconnect") } else { (c["canSignIn"] == true).then_some("s sign in") };
    let line = first.into_iter().chain(["x remove", "^r check again", "↑↓ scroll", "esc back"]);
    line.collect::<Vec<_>>().join(" · ")
}
